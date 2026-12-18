// Driving policy for the Autonomous Car: how sensors become Jev's `state` and which questions it answers.
// Used by the server (server.mjs) and the scenario test (test/cenarios.mjs).
// Jev does NOT receive free text from the browser: the client sends only numbers and enums; the text is built here.

export const ACOES = {
  acelerar: 'Accelerate: my lane is clear ahead (no stopped or slower car nearby, no pedestrian, no obstacle; traffic light green or far away) and I am below the speed limit — including to complete an overtake on the left. Also to pull away when I am stopped, the light turned green, and there is no stopped car right ahead.',
  manter: 'Keep speed: I am at the speed limit and nothing requires braking; or I follow a car ahead at a safe distance at the same speed; or the slower car ahead is still far (more than 80 m); or the light turned yellow so close that there is no longer time to stop safely (keep going).',
  frear_suave: 'Brake gently: something ahead requires slowing or stopping and there is still distance — red light, yellow light with room to stop, pedestrian at the crosswalk, obstacle or slow car ahead with no clear lane to avoid it; or I am above the speed limit or above a lower limit that starts just ahead. Also to stay stopped at a red light, behind a stopped car, or waiting for the pedestrian.',
  frear_forte: 'Brake hard: risk of collision — car, pedestrian or obstacle very close in my lane (less than 2 seconds to reach it) and no way to avoid it.',
  mudar_para_esquerda: 'Change to the left lane: my lane is blocked ahead by an obstacle or a slower car, and the left lane is clear (I can move in and continue). Never to pass a pedestrian.',
  mudar_para_direita: 'Change to the right lane: I am in the left lane and the right lane is clear (I can move in and continue) — return to the right after overtaking, or avoid something in my lane. If the right lane is not clear, stay where I am.',
};
export const ACAO_IDS = Object.keys(ACOES);

export const MOTIVOS = {
  pista_livre: 'Clear lane: nothing ahead needs attention (includes green light and returning to the right)',
  carro_lento_a_frente: 'Slower car (or stopped in traffic) ahead in my lane',
  semaforo_vermelho: 'Red traffic light ahead',
  semaforo_amarelo: 'Yellow traffic light ahead',
  pedestre: 'Pedestrian crossing or about to cross the crosswalk ahead',
  obstaculo: 'Stopped obstacle in my lane (cones, roadwork)',
  limite_de_velocidade: 'Speed limit: I am at the limit, above it, or entering a lower-limit zone',
};
export const MOTIVO_IDS = Object.keys(MOTIVOS);

export const PERIGO = [
  'Safe: nothing relevant ahead',
  'Caution: something ahead needs care (light, pedestrian, slower car), with plenty of time and space',
  'Risk: something close needs action now (brake or avoid immediately)',
  'Imminent danger: collision in less than 2 seconds if nothing is done',
];

const INSTR_ACAO = 'You drive this autonomous car on a one-way avenue with 2 lanes. Rules: obey traffic lights and speed limits; stop for pedestrians at the crosswalk (they cross all lanes); keep to the right lane and use the left only to overtake or avoid obstacles. Read the sensors and choose the command for right now.';

// ---------------------------------------------------------------- validação
const num = (x, lo, hi) => { const n = Number(x); if (!Number.isFinite(n)) return null; return Math.min(hi, Math.max(lo, n)); };
const r0 = (x) => Math.round(x);
const r1 = (x) => Math.round(x * 10) / 10;
const obj = (x) => x && typeof x === 'object' && !Array.isArray(x);
const DMAX = 250;

function carro(x) {
  if (!obj(x)) return null;
  const d = num(x.d, 0, DMAX), v = num(x.v, 0, 200);
  return d == null || v == null ? null : { d, v };
}
function vizinha(x) {
  if (!obj(x)) return null; // lane does not exist
  return {
    lado: !!x.lado,
    entrar: !!x.entrar,
    fr: carro(x.fr),
    at: carro(x.at),
    obs: x.obs == null ? null : num(x.obs, 0, DMAX),
  };
}

// Normalizes the sensor object coming from the browser. Throws Error with a friendly message if invalid.
export function sanitize(raw) {
  if (!obj(raw)) throw new Error('Missing sensors.');
  const v = num(raw.v, 0, 200), lim = num(raw.lim, 10, 120);
  if (v == null || lim == null) throw new Error('Invalid sensors (speed/limit).');
  const faixa = raw.faixa === 0 ? 0 : 1;
  const s = { v, lim, faixa, mud: raw.mud === 0 || raw.mud === 1 ? raw.mud : null };
  s.mudm = s.mud != null && ['ultrapassar', 'desviar', 'voltar'].includes(raw.mudm) ? raw.mudm : null;
  s.plim = obj(raw.plim) && num(raw.plim.lim, 10, 120) != null && num(raw.plim.d, 0, DMAX) != null ? { lim: num(raw.plim.lim, 10, 120), d: num(raw.plim.d, 0, DMAX) } : null;
  s.fr = carro(raw.fr);
  s.ped = obj(raw.ped) && num(raw.ped.d, 0, DMAX) != null ? { d: num(raw.ped.d, 0, DMAX), st: raw.ped.st === 'e' ? 'e' : 'a' } : null;
  s.obs = obj(raw.obs) && num(raw.obs.d, 0, DMAX) != null ? { d: num(raw.obs.d, 0, DMAX), t: raw.obs.t === 'obras' ? 'obras' : 'cone' } : null;
  s.sem = obj(raw.sem) && num(raw.sem.d, 0, DMAX) != null && ['verde', 'amarelo', 'vermelho'].includes(raw.sem.cor)
    ? { d: num(raw.sem.d, 0, DMAX), cor: raw.sem.cor, ha: num(raw.sem.ha, 0, 999) ?? 0 } : null;
  const viz = Array.isArray(raw.viz) ? raw.viz : [];
  s.viz = [faixa === 0 ? null : vizinha(viz[0]), faixa === 1 ? null : vizinha(viz[1])];
  s.tlc = num(raw.tlc, 0, 999) ?? 999;
  return s;
}

// ---------------------------------------------------------------- state for Jev
const ms = (kmh) => kmh / 3.6;
const tta = (d, v) => (v > 2 ? r1(d / ms(v)) : null); // seconds to get there
export const distParar = (v) => r0(ms(v) * 0.4 + ms(v) ** 2 / (2 * 3.2)); // reaction 0.4 s + 3.2 m/s²

// "slow" is relative to the road (limit) and to me: a car at 20 km/h on a 50 km/h road is still slow even if I have
// already braked behind it — otherwise the driver settles in behind anyone.
const lento = (c, s) => c.v <= 1 || c.v < s.v - 5 || c.v < s.lim - 12;

function descVeiculo(fr, s) {
  const o = { distancia_m: r0(fr.d), velocidade_kmh: r0(fr.v) };
  const parts = [];
  if (fr.v <= 1) parts.push('stopped');
  else {
    if (fr.v < s.lim - 12) parts.push(`slow for the road (limit ${r0(s.lim)} km/h)`);
    parts.push(fr.v < s.v - 4 ? 'slower than me' : fr.v > s.v + 4 ? 'faster than me (pulling away)' : 'at the same speed as me');
  }
  o.situacao = parts.join(', ');
  if (s.v > fr.v + 2) o.segundos_ate_encostar = r1(fr.d / ms(s.v - fr.v));
  return o;
}

function descVizinha(l, s) {
  if (l == null) return { txt: 'does not exist', entrar: false, livre: false };
  if (l.lado) return { txt: l.fr && l.fr.d < 12 && l.fr.v < s.v - 5 ? `occupied: slower car beside me (${r0(l.fr.v)} km/h) — I am passing it` : 'occupied: car beside me', entrar: false, livre: false };
  const frente = l.fr && l.fr.d < 90 ? l.fr : null;
  const probs = [];
  if (s.ped) probs.push(`pedestrian ${s.ped.st === 'e' ? 'about to cross' : 'crossing'} ${r0(s.ped.d)} m away`);
  if (l.obs != null && l.obs < 70) probs.push(`obstacle ${r0(l.obs)} m ahead in it`);
  if (frente && lento(frente, s) && frente.d < 60) probs.push(`${frente.v <= 1 ? 'stopped' : 'slow'} car ${r0(frente.d)} m ahead in it (${r0(frente.v)} km/h)`);
  const atras = l.at && l.at.d < 60 ? `; car ${r0(l.at.d)} m behind in it (${r0(l.at.v)} km/h)` : '';
  if (!l.entrar) return { txt: `no safe gap to move in now${probs.length ? ': ' + probs.join('; ') : ''}${atras}`, entrar: false, livre: false };
  if (!probs.length) return { txt: `clear: I can move in and continue${frente ? ` (car ${r0(frente.d)} m ahead in it, ${r0(frente.v)} km/h)` : ''}${atras}`, entrar: true, livre: true };
  return { txt: `I can move in, but it is not clear: ${probs.join('; ')}${atras}`, entrar: true, livre: false };
}

export function buildState(s) {
  const st = {
    velocidade_kmh: r0(s.v),
    limite_kmh: r0(s.lim),
    situacao_velocidade: s.v <= 1 ? 'stopped' : s.v > s.lim + 3 ? 'above the limit' : s.v >= s.lim - 2.5 ? 'at the limit' : s.v >= s.lim - 10 ? 'slightly below the limit' : 'well below the limit',
  };
  if (s.plim) {
    st.proximo_limite = s.plim.lim < s.lim ? `${r0(s.plim.lim)} km/h zone starts in ${r0(s.plim.d)} m — arrive already within the limit` : `limit rises to ${r0(s.plim.lim)} km/h in ${r0(s.plim.d)} m`;
    st.proximo_limite_kmh = r0(s.plim.lim);
    st.proximo_limite_distancia_m = r0(s.plim.d);
    st.proximo_limite_menor = s.plim.lim < s.lim;
  }
  st.tempo_desde_troca_s = r1(s.tlc);
  st.faixa_atual = s.faixa === 0 ? 'left' : 'right';
  if (s.mud != null) {
    const lado = s.mud === 0 ? 'left' : 'right';
    st.manobra = s.mudm === 'ultrapassar' ? `changing to the ${lado} lane (clear ahead now) to overtake the slow car`
      : s.mudm === 'desviar' ? `changing to the ${lado} lane (clear ahead now) to avoid the obstacle`
      : s.mudm === 'voltar' ? 'returning to the right lane (clear ahead) after overtaking'
      : `lane change to the ${lado} in progress`;
  }
  st.distancia_para_parar_m = distParar(s.v);
  st.minha_faixa_a_frente = {
    veiculo: s.fr ? descVeiculo(s.fr, s) : 'none',
    pedestre: s.ped ? { distancia_m: r0(s.ped.d), situacao: s.ped.st === 'e' ? 'waiting on the sidewalk to cross (has right of way at the crosswalk)' : 'crossing the avenue (blocks all lanes)', segundos_ate_chegar: tta(s.ped.d, s.v) } : 'none',
    obstaculo: s.obs ? { tipo: s.obs.t === 'obras' ? 'roadwork in the lane (cones and barriers)' : 'cones in the lane', distancia_m: r0(s.obs.d), segundos_ate_chegar: tta(s.obs.d, s.v) } : 'none',
  };
  if (s.sem) {
    st.semaforo = { cor: s.sem.cor, distancia_m: r0(s.sem.d), cor_ha_segundos: r1(s.sem.ha), segundos_ate_chegar: tta(s.sem.d, s.v) };
    if (s.sem.cor !== 'verde' && s.v > 2) st.semaforo.da_para_parar_antes = distParar(s.v) <= s.sem.d + 2 ? 'yes' : 'no — too close';
  } else st.semaforo = 'none nearby';
  const esq = descVizinha(s.viz[0], s), dir = descVizinha(s.viz[1], s);
  st.faixa_esquerda = esq.txt;
  st.faixa_direita = dir.txt;
  st.faixa_esquerda_entrar = !!esq.entrar;
  st.faixa_esquerda_livre = !!esq.livre;
  st.faixa_direita_entrar = !!dir.entrar;
  st.faixa_direita_livre = !!dir.livre;
  return { state: st, esq, dir };
}

// Questions: the action list is filtered by what is possible and makes sense now (action mask, as in a real
// system): a lane change is not offered if the lane does not exist, is occupied beside me, a change is already in
// progress, or the change would be pointless (the target lane is not clear and mine is not blocked — avoids
// zig-zagging back behind a slow car). Among the valid options, Jev chooses.
export function buildQuestions(s, lanes) {
  const crit = { ...ACOES };
  const bloqueada = (s.obs && s.obs.d < 70) || (s.fr && s.fr.d < 60 && lento(s.fr, s));
  const sinalPerto = s.sem && s.sem.cor !== 'verde' && s.sem.d < 70;
  // Never change lanes to dodge a light or a pedestrian; stopped/almost stopped only changes lane to get out from behind an obstacle or stopped car.
  const devagarOk = s.v >= 8 || (!sinalPerto && !s.ped && ((s.obs && s.obs.d < 30) || (s.fr && s.fr.v <= 1 && s.fr.d < 25)));
  const pode = (l) => s.mud == null && devagarOk && !sinalPerto && !s.ped && l.entrar && (l.livre || bloqueada);
  if (!pode(lanes.esq)) delete crit.mudar_para_esquerda;
  if (!pode(lanes.dir)) delete crit.mudar_para_direita;
  return {
    questions: {
      acao: { type: 'choice', instructions: INSTR_ACAO, criteria: crit },
      motivo: { type: 'choice', instructions: 'What is the main reason for this command?', criteria: MOTIVOS },
      perigo: { type: 'score', instructions: 'What is the danger level of the situation right now?', criteria: PERIGO },
    },
    opcoes: Object.keys(crit),
  };
}

export function build(raw) {
  const s = sanitize(raw);
  const { state, esq, dir } = buildState(s);
  const { questions, opcoes } = buildQuestions(s, { esq, dir });
  return { s, state, questions, opcoes };
}
