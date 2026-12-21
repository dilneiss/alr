// The Game that Reads You: a ship shooter where Jev is the DIRECTOR. Every 4 s the code measures how you play and puts it into words;
// Jev decides how you are, the next wave (closed list of 7), whether to help now and the intensity.
// To adapt it to your game, quiz or training: replace the measures (emPalavras), the ONDAS and the question rules; your code
// sends the measures in the "dirigir" play and applies the answer (see aplicarDecisao in jogo.js).

// the 7 waves the director can choose from (the screen uses the same id; the game never receives a wave that does not exist)
const ONDAS = [
  { id: 'enxame', nome: 'slow swarm', curto: 'Swarm', icone: '🐝', desc: 'slow swarm: many slow drones, easy to shoot down, with few bullets. A medium-easy wave, to vary things while the player is on point' },
  { id: 'cacadores', nome: 'fast hunters', curto: 'Hunters', icone: '🎯', desc: 'fast hunters: ships that dive at the player and shoot aiming at them. A hard wave, for whoever is finding it easy' },
  { id: 'meteoros', nome: 'meteor shower', curto: 'Meteors', icone: '☄️', desc: 'meteor shower: rocks falling diagonally, the big ones break apart; the challenge is dodging. A medium-hard wave' },
  { id: 'chefe', nome: 'boss', curto: 'Boss', icone: '👑', desc: 'boss: the mothership with a health bar and bursts of shots in a circle. The hardest wave: only for whoever is bored, finding it far too easy' },
  { id: 'bonus', nome: 'bonus wave', curto: 'Bonus', icone: '💎', desc: 'bonus wave: golden crystals that do not shoot, are worth many points and drop items. Help and reward, for whoever is frustrated' },
  { id: 'respiro', nome: 'breather', curto: 'Breather', icone: '🌙', desc: 'breather: almost no enemies for a few seconds. For whoever is frustrated and needs to recover, or for whoever dropped the controls' },
  { id: 'formacao', nome: 'formation', curto: 'Formation', icone: '🛸', desc: 'formation: a block of ships that slides from side to side and sends one at a time diving. A medium wave, the most classic one, for whoever is on point' },
];

const ESTADOS = [
  { id: 'entediado', rotulo: 'bored', emoji: '😴', cor: '#fbbf24', desc: 'bored, far too easy: has been a good while or a long while without taking damage and shoots down most of them; the game does not challenge. Never for whoever just started playing (it is still early)' },
  { id: 'no_ponto', rotulo: 'on point', emoji: '😃', cor: '#34d399', desc: 'on point: challenged and having fun; takes a hit now and then and recovers, dodges by a hair, shoots down a good part of the enemies. Also whoever just started playing (still too early to judge)' },
  { id: 'frustrado', rotulo: 'frustrated', emoji: '😣', cor: '#fb7185', desc: 'frustrated, far too hard: died, took too many hits or is hanging by a thread' },
  { id: 'distraido', rotulo: 'distracted', emoji: '💤', cor: '#94a3b8', desc: 'distracted or stopped playing: dropped the controls (no command for several seconds), the ship stays still' },
];

const NIVEIS = ['very calm', 'mild', 'normal', 'strong', 'maximum'];
const NOME_ONDA = Object.fromEntries(ONDAS.map((o) => [o.id, o.nome]));

// ---------- numbers → words (measured rule: counting and comparing stay with the code) ----------
const num = (v, a, b) => { v = Number(v); return Number.isFinite(v) ? Math.min(b, Math.max(a, v)) : a; };
const seg = (s) => { s = Math.round(s); return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')} s`; };
const pct = (p) => `${Math.round(p * 100)}%`;

// returns { jogador: [short sentences], situacao: 'frase', itens: [{ k, t, tom }] } from the measurements the screen sends.
// "itens" is only for the screen: the kind of signal (k) and which reading it points to (tom), to colour the panel.
export function emPalavras(d = {}) {
  const jog = num(d.jogando_s, 0, 36000);
  const tiros = Math.round(num(d.tiros, 0, 99));
  const mortes = Math.round(num(d.mortes, 0, 99));
  const vmax = Math.round(num(d.vida_max, 1, 9)) || 3;
  const vida = Math.round(num(d.vida, 0, vmax));
  const semDano = num(d.sem_dano_s, 0, 36000);
  const ap = Math.round(num(d.apareceram, 0, 999));
  const ab = Math.min(ap, Math.round(num(d.abatidos, 0, 999)));
  const disp = Math.round(num(d.disparos, 0, 99999));
  const acert = Math.min(disp, Math.round(num(d.acertos, 0, 99999)));
  const mov = num(d.movimento, 0, 1), amp = num(d.amplitude, 0, 1);
  const semCmd = num(d.sem_comando_s, 0, 36000);
  const triz = Math.round(num(d.triz, 0, 99));
  const itens = [];
  const add = (k, t, tom = '') => itens.push({ k, t, tom });
  const cedo = jog < 12;
  add('tempo', cedo ? `started playing ${seg(jog)} ago: still early, cannot say it is too easy` : `playing for ${seg(jog)}`);
  const naJanela = jog < 15 ? ` (in ${seg(jog)} of play)` : '';
  add('tiros', (tiros === 0 ? 'took no hits' : tiros === 1 ? 'took 1 hit' : tiros === 2 ? 'took 2 hits (several)' : `took ${tiros} hits (many)`) + naJanela,
    tiros >= 3 ? 'frustrado' : tiros === 0 && !cedo ? 'entediado' : '');
  if (mortes) {
    const ha = d.morreu_ha_s == null ? 0 : num(d.morreu_ha_s, 0, 3600);
    add('mortes', `${mortes === 1 ? 'died once' : `died ${mortes} times`} (lost all lives), ${ha < 6 ? 'just now' : `the last one ${seg(ha)} ago`}`, ha < 6 ? 'frustrado' : '');
  }
  add('vida', vida >= vmax ? `full health (${vida} of ${vmax})` : vida <= 1 ? `health ${vida} of ${vmax} (by a thread)` : `health ${vida} of ${vmax}`, vida <= 1 ? 'frustrado' : '');
  if (d.escudo) add('escudo', 'the shield is on');
  const sd = seg(semDano);
  const nunca = semDano >= jog - 0.5;
  if (nunca) add('semdano', cedo ? 'no damage taken in this match yet' : `never took damage in this match: ${sd} ${semDano < 20 ? '(a good while)' : '(a long while)'}`, cedo ? '' : 'entediado');
  else add('semdano', semDano < 5 ? `${sd} without damage (just took damage)` : semDano < 12 ? `${sd} without damage (recovering)` : semDano < 20 ? `${sd} without damage (a good while)` : `${sd} without damage (a long while)`,
    semDano < 5 ? 'frustrado' : semDano >= 12 ? 'entediado' : 'no_ponto');
  const chefe = d.chefe_vida == null ? null : num(d.chefe_vida, 0, 1);
  if (chefe != null) add('chefe', `fighting the boss: it still has ${pct(chefe)} of its health`);
  else if (ap < 3) add('calma', 'almost no enemies showed up (calm wave)');
  else {
    const r = ab / ap;
    add('abates', r >= 0.85 ? `shot down almost every enemy (${ab} of ${ap})` : r >= 0.6 ? `shot down most enemies (${ab} of ${ap})` : r >= 0.35 ? `shot down some enemies (${ab} of ${ap})` : `shot down few enemies (${ab} of ${ap})`,
      r >= 0.85 ? 'entediado' : r < 0.35 ? 'frustrado' : '');
  }
  // the shot is automatic: a good part goes into empty space, so 30% already is good aim
  if (disp >= 12 && ap >= 3) { const p = acert / disp; add('mira', p >= 0.3 ? `good aim: ${pct(p)} of the shots hit` : p >= 0.12 ? `average aim: ${pct(p)} of the shots hit` : `weak aim: ${pct(p)} of the shots hit`); }
  add('movimento', mov >= 0.6 ? (amp >= 0.5 ? 'moves all the time, all over the screen' : 'moves all the time') : mov >= 0.3 ? 'moves a lot' : mov >= 0.1 ? 'moves little' : 'almost still', mov < 0.1 ? 'distraido' : '');
  add('comando', semCmd >= 6 ? `no command for ${seg(semCmd)} (dropped the controls)` : semCmd >= 3 ? `no command for ${seg(semCmd)}` : 'playing: last command right now', semCmd >= 6 ? 'distraido' : '');
  add('triz', triz === 0 ? 'no dodge by a hair' : triz === 1 ? '1 dodge by a hair' : triz === 2 ? '2 dodges by a hair' : `${triz} dodges by a hair (playing on the edge)`, triz >= 3 ? 'no_ponto' : '');

  const o = d.onda && typeof d.onda === 'object' ? d.onda : {};
  const it = Math.round(num(o.intensidade, 0, 4));
  const resta = num(o.resta_s, 0, 600);
  const partes = [`wave ${Math.round(num(o.n, 1, 999))} (${NOME_ONDA[o.tipo] || 'warm-up'}), current intensity ${NIVEIS[it]} (${it} of 4), ${resta >= 1 ? `${seg(resta)} left to finish` : 'finishing now'}`];
  const ant = (Array.isArray(d.anteriores) ? d.anteriores : []).filter((x) => NOME_ONDA[x]).slice(0, 3);
  partes.push(ant.length ? `previous waves: ${ant.map((x) => NOME_ONDA[x]).join(', ')}` : 'this is the first wave');
  const ch = d.chefe_ha == null ? null : Math.round(num(d.chefe_ha, 0, 999));
  partes.push(ch == null ? 'no boss in this match yet' : ch === 0 ? 'the boss is the current wave' : `the last boss was ${ch} ${ch === 1 ? 'wave' : 'waves'} ago`);
  return { jogador: itens.map((x) => x.t), situacao: partes.join('; '), itens };
}

// next-wave options in this call: never repeats the current wave; nothing from the hunters in the first 12 s; the boss only after
// 20 s of play and 3 waves after the last one (game rule in code: Jev only chooses among what can happen)
export function ondasPossiveis(d = {}) {
  const atual = d.onda && d.onda.tipo;
  const ch = d.chefe_ha == null ? null : Number(d.chefe_ha);
  const jog = Number(d.jogando_s) || 0;
  return ONDAS.filter((o) => o.id !== atual
    && !(o.id === 'chefe' && ((ch != null && ch < 3) || jog < 20))
    && !(o.id === 'cacadores' && jog < 12));
}

export default {
  id: 'jogo-le-voce',
  titulo: 'The Game That Reads You',
  emoji: '👾',
  categoria: 'ao-vivo',
  ordem: 0.9,
  resumo: 'A ship shooter that notices whether you are bored, challenged or frustrated, and changes the next wave on the spot.',
  descricao: 'You fly a neon ship and, every 4 seconds, the code puts the way you play into words (hits taken, dodges by a hair, time without damage, whether you dropped the controls) and Jev decides in ~0.3 s how you are, which of the 7 waves comes next, whether you get a shield and the intensity: play badly and the game helps, play well and the boss arrives. Closed list of waves and a threshold on the help: the game never breaks nor waits for the answer. To adapt, replace the measures and the waves with the levels of your game, the questions of your quiz or the sets of your training.',
  marcas: ['instant', 'closed list', 'threshold'],
  motor: 'palco',
  tema: { acento: '#a855f7', acento2: '#22d3ee' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'jogo',
    comoTestar: 'play with the arrows, WASD or the mouse (on mobile, drag your finger). Play badly on purpose for about 10 seconds: the director notices and helps. Then play well: it sends the boss.',
  },
  // for the screen (palco.js): the same decision ids
  ondas: ONDAS,
  estados: ESTADOS,
  niveis: NIVEIS,
  emPalavras,
  diretor: { cadencia: 4, limiarAjuda: 0.6, limiarCorte: 0.5 },
  contexto: {
    jogo: 'neon ship game: the ship shoots on its own, the player only dodges and takes position; enemies come in waves',
    papel_do_jev: 'game director: reads the player every 4 seconds and chooses what comes next so they stay on point',
  },
  decisoes: [
    {
      id: 'estado_jogador', tipo: 'choice', titulo: 'How the player is',
      pergunta: 'You are the director of a ship game. Read how the player played in the last 15 seconds (the «jogador» list, already in words) and say how they are NOW. Decide in this order: (0) just started playing (early to judge) → no_ponto; (1) dropped the controls (no command for several seconds) → distraido, even if taking no hits; (2) died just now, took too many hits or is hanging by a thread (even with the shield on) → frustrado; (3) is playing actively (giving commands), took no hit in the last 15 s, has been a good while or a long while without damage, shoots down most or almost all enemies (in a calm wave or against the boss, not getting hit is enough) and has at most 2 dodges by a hair → entediado (far too easy); (4) the rest → no_ponto: whoever took 1 or 2 hits and recovers, whoever died longer ago and is recovering, whoever dodges by a hair several times.',
      opcoes: ESTADOS.map((e) => ({ id: e.id, rotulo: e.rotulo, icone: e.emoji, cor: e.cor, desc: e.desc })),
    },
    {
      id: 'proxima_onda', tipo: 'choice', titulo: 'Next wave',
      pergunta: 'You are the director of a ship game: choose the NEXT wave of enemies to keep the player on point (neither too easy nor too hard). First see in the «jogador» list how they are, then choose the wave. In this order: (0) just started playing (early to judge) → formacao, enxame or meteoros. (1) dropped the controls (no command for several seconds) → respiro; if respiro is not among the options, bonus. (2) frustrado: died just now, took too many hits or is hanging by a thread (even with the shield on) → bonus or respiro. (3) entediado (only whoever took NO hit and did NOT die in the last 15 s): is playing actively (giving commands), has been a good while or a long while without damage and shoots down most or almost all (in a calm wave or against the boss, not getting hit is enough) → chefe; if chefe is not among the options (for instance, right after a boss), cacadores or meteoros, never enxame. (4) on point, all the rest (took 1 or 2 hits and recovers, died longer ago and is recovering, dodges by a hair several times) → formacao, enxame or meteoros, preferably one that is NOT among the previous waves in «situacao». For whoever is on point, NEVER chefe nor cacadores.',
      opcoes: ONDAS.map((o) => ({ id: o.id, rotulo: o.curto, icone: o.icone, desc: o.desc })),
    },
    {
      id: 'ajudar', tipo: 'noul', titulo: 'Help now', rotulo: 'drop a shield or extra life', icone: '🛡️', tom: 'bom', limiar: 0.6,
      pergunta: 'Should the game drop a help NOW (a shield or an extra life) near the player ship? YES whenever they are being hit right now: health by a thread, or died just now, or took too many hits and just took damage (also true for whoever dropped the controls). NO in these cases: (1) the shield is already on, even with health by a thread; (2) took no hit, or took 1 or 2 and is recovering, or died longer ago and already recovered; (3) full health with no recent hits; (4) playing well or bored.',
    },
    {
      id: 'intensidade', tipo: 'score', titulo: 'Intensity',
      pergunta: 'How strong should the game be from now on (number and speed of enemies and shots)? Choose by the way the player is in the «jogador» list, level by level (dropping the controls means very calm, even if taking hits).',
      niveis: [
        { rotulo: 'very calm', desc: 'for whoever dropped the controls (no command for several seconds) or is losing all lives' },
        { rotulo: 'mild', desc: 'for whoever is frustrated: died just now, took too many hits or is hanging by a thread' },
        { rotulo: 'normal', desc: 'for whoever is on point: took 1 or 2 hits and recovers, dodges by a hair, or just started playing' },
        { rotulo: 'strong', desc: 'for whoever is starting to find it easy: no hit in the last 15 s and a good while without damage' },
        { rotulo: 'maximum', desc: 'for whoever is bored: no hit in the last 15 s and a long while without damage' },
      ],
    },
  ],
  jogadas: {
    // every ~4 s of play and at the end of every wave: the MEASURES go as numbers and become words here (on the server)
    dirigir: {
      estado: (d) => { const p = emPalavras(d); return { jogador: p.jogador, situacao: p.situacao }; },
      perguntas: (d) => [
        { chave: 'estado_jogador', decisao: 'estado_jogador' },
        { chave: 'proxima_onda', decisao: 'proxima_onda', opcoes: ondasPossiveis(d).map((o) => ({ id: o.id, desc: o.desc })) },
        { chave: 'ajudar', decisao: 'ajudar' },
        { chave: 'intensidade', decisao: 'intensidade' },
      ],
    },
  },
  testes: [
    { titulo: 'getting hammered in the formation', jogada: 'dirigir',
      dados: { jogando_s: 40, tiros: 3, mortes: 0, vida: 1, vida_max: 3, sem_dano_s: 2, abatidos: 5, apareceram: 16, disparos: 120, acertos: 22, movimento: 0.7, amplitude: 0.6, sem_comando_s: 0, triz: 1, onda: { n: 3, tipo: 'formacao', intensidade: 2, resta_s: 6 }, anteriores: ['enxame', 'meteoros'], chefe_ha: null },
      esperado: { estado_jogador: 'frustrado', proxima_onda: ['bonus', 'respiro'], ajudar: true, intensidade: [0, 1] } },
    { titulo: 'just died to the hunters', jogada: 'dirigir',
      dados: { jogando_s: 55, tiros: 4, mortes: 1, morreu_ha_s: 3, vida: 3, vida_max: 3, sem_dano_s: 3, abatidos: 6, apareceram: 20, disparos: 140, acertos: 30, movimento: 0.75, amplitude: 0.7, sem_comando_s: 0, triz: 0, onda: { n: 4, tipo: 'cacadores', intensidade: 3, resta_s: 5 }, anteriores: ['formacao', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'frustrado', proxima_onda: ['bonus', 'respiro'], ajudar: true, intensidade: [0, 1] } },
    { titulo: 'flying without damage, no boss yet', jogada: 'dirigir',
      dados: { jogando_s: 70, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 45, abatidos: 30, apareceram: 32, disparos: 140, acertos: 80, movimento: 0.8, amplitude: 0.7, sem_comando_s: 0, triz: 1, onda: { n: 5, tipo: 'formacao', intensidade: 2, resta_s: 4 }, anteriores: ['meteoros', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'entediado', proxima_onda: 'chefe', ajudar: false, intensidade: [3, 4] } },
    { titulo: 'bored right after a boss', jogada: 'dirigir',
      dados: { jogando_s: 120, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 50, abatidos: 25, apareceram: 26, disparos: 150, acertos: 90, movimento: 0.8, amplitude: 0.6, sem_comando_s: 0, triz: 0, onda: { n: 8, tipo: 'bonus', intensidade: 3, resta_s: 3 }, anteriores: ['chefe', 'formacao'], chefe_ha: 1 },
      esperado: { estado_jogador: 'entediado', proxima_onda: ['cacadores', 'meteoros'], ajudar: false, intensidade: [3, 4] } },
    { titulo: 'on point: one hit and many dodges', jogada: 'dirigir',
      dados: { jogando_s: 50, tiros: 1, mortes: 0, vida: 2, vida_max: 3, sem_dano_s: 9, abatidos: 14, apareceram: 20, disparos: 130, acertos: 50, movimento: 0.65, amplitude: 0.6, sem_comando_s: 0, triz: 3, onda: { n: 4, tipo: 'meteoros', intensidade: 2, resta_s: 5 }, anteriores: ['formacao', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'no_ponto', proxima_onda: ['formacao', 'enxame'], ajudar: false, intensidade: 2 } },
    { titulo: 'dropped the controls', jogada: 'dirigir',
      dados: { jogando_s: 80, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 20, abatidos: 2, apareceram: 12, disparos: 60, acertos: 4, movimento: 0.02, amplitude: 0.05, sem_comando_s: 10, triz: 0, onda: { n: 5, tipo: 'enxame', intensidade: 2, resta_s: 6 }, anteriores: ['formacao', 'meteoros'], chefe_ha: null },
      esperado: { estado_jogador: 'distraido', proxima_onda: 'respiro', ajudar: false, intensidade: 0 } },
    { titulo: 'still and getting hit', jogada: 'dirigir',
      dados: { jogando_s: 90, tiros: 2, mortes: 0, vida: 1, vida_max: 3, sem_dano_s: 1, abatidos: 3, apareceram: 14, disparos: 70, acertos: 6, movimento: 0, amplitude: 0, sem_comando_s: 12, triz: 0, onda: { n: 6, tipo: 'formacao', intensidade: 2, resta_s: 7 }, anteriores: ['enxame', 'meteoros'], chefe_ha: null },
      esperado: { estado_jogador: 'distraido', proxima_onda: 'respiro', ajudar: true, intensidade: 0 } },
    { titulo: 'start of the game', jogada: 'dirigir',
      dados: { jogando_s: 5, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 5, abatidos: 4, apareceram: 6, disparos: 40, acertos: 12, movimento: 0.6, amplitude: 0.4, sem_comando_s: 0, triz: 0, onda: { n: 1, tipo: 'enxame', intensidade: 2, resta_s: 6 }, anteriores: [], chefe_ha: null },
      esperado: { estado_jogador: 'no_ponto', proxima_onda: ['formacao', 'meteoros'], ajudar: false, intensidade: 2 } },
    { titulo: 'recovering after the help', jogada: 'dirigir',
      dados: { jogando_s: 60, tiros: 2, mortes: 0, vida: 2, vida_max: 3, sem_dano_s: 10, abatidos: 12, apareceram: 16, disparos: 110, acertos: 45, movimento: 0.7, amplitude: 0.6, sem_comando_s: 0, triz: 2, onda: { n: 5, tipo: 'bonus', intensidade: 1, resta_s: 3 }, anteriores: ['formacao', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'no_ponto', proxima_onda: ['meteoros', 'formacao', 'enxame'], ajudar: false, intensidade: [1, 2] } },
    { titulo: 'on the edge against the hunters', jogada: 'dirigir',
      dados: { jogando_s: 100, tiros: 1, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 13, abatidos: 20, apareceram: 26, disparos: 160, acertos: 70, movimento: 0.9, amplitude: 0.8, sem_comando_s: 0, triz: 6, onda: { n: 7, tipo: 'cacadores', intensidade: 3, resta_s: 4 }, anteriores: ['formacao', 'meteoros'], chefe_ha: 3 },
      esperado: { estado_jogador: 'no_ponto', proxima_onda: ['enxame', 'formacao', 'meteoros'], ajudar: false, intensidade: [2, 3] } },
    { titulo: 'boss crushed without damage', jogada: 'dirigir',
      dados: { jogando_s: 150, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 60, abatidos: 9, apareceram: 9, disparos: 200, acertos: 150, movimento: 0.85, amplitude: 0.7, sem_comando_s: 0, triz: 0, onda: { n: 9, tipo: 'chefe', intensidade: 3, resta_s: 0 }, anteriores: ['formacao', 'bonus'], chefe_ha: 0, chefe_vida: 0.2 },
      esperado: { estado_jogador: 'entediado', proxima_onda: ['cacadores', 'meteoros'], ajudar: false, intensidade: [3, 4] } },
    { titulo: 'frustrated at the boss', jogada: 'dirigir',
      dados: { jogando_s: 140, tiros: 3, mortes: 0, vida: 1, vida_max: 3, sem_dano_s: 2, abatidos: 2, apareceram: 6, disparos: 150, acertos: 40, movimento: 0.8, amplitude: 0.7, sem_comando_s: 0, triz: 1, onda: { n: 9, tipo: 'chefe', intensidade: 3, resta_s: 0 }, anteriores: ['formacao', 'meteoros'], chefe_ha: 0, chefe_vida: 0.85 },
      esperado: { estado_jogador: 'frustrado', proxima_onda: ['bonus', 'respiro'], ajudar: true, intensidade: [0, 1] } },
    { titulo: 'health by a thread, but already shielded', jogada: 'dirigir',
      dados: { jogando_s: 45, tiros: 2, mortes: 0, vida: 1, vida_max: 3, escudo: true, sem_dano_s: 3, abatidos: 6, apareceram: 15, disparos: 100, acertos: 25, movimento: 0.7, amplitude: 0.5, sem_comando_s: 0, triz: 1, onda: { n: 3, tipo: 'meteoros', intensidade: 2, resta_s: 6 }, anteriores: ['formacao', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'frustrado', proxima_onda: ['bonus', 'respiro'], ajudar: false } },
    { titulo: 'playing well, took 1 hit just now', jogada: 'dirigir',
      dados: { jogando_s: 80, tiros: 1, mortes: 0, vida: 2, vida_max: 3, sem_dano_s: 1, abatidos: 22, apareceram: 25, disparos: 150, acertos: 75, movimento: 0.8, amplitude: 0.7, sem_comando_s: 0, triz: 2, onda: { n: 6, tipo: 'formacao', intensidade: 2, resta_s: 6 }, anteriores: ['meteoros', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'no_ponto', ajudar: false, intensidade: 2 } },
    { titulo: 'a long while without damage, health 2', jogada: 'dirigir',
      dados: { jogando_s: 90, tiros: 0, mortes: 0, vida: 2, vida_max: 3, sem_dano_s: 28, abatidos: 24, apareceram: 26, disparos: 150, acertos: 80, movimento: 0.7, amplitude: 0.6, sem_comando_s: 0, triz: 0, onda: { n: 6, tipo: 'enxame', intensidade: 2, resta_s: 4 }, anteriores: ['formacao', 'meteoros'], chefe_ha: null },
      esperado: { estado_jogador: 'entediado', proxima_onda: 'chefe', ajudar: false, intensidade: [3, 4] } },
    { titulo: 'died 13 s ago and recovered', jogada: 'dirigir',
      dados: { jogando_s: 20, tiros: 2, mortes: 1, morreu_ha_s: 13, vida: 3, vida_max: 3, sem_dano_s: 12.8, abatidos: 7, apareceram: 10, disparos: 160, acertos: 60, movimento: 0.76, amplitude: 0.6, sem_comando_s: 0, triz: 1, onda: { n: 2, tipo: 'bonus', intensidade: 1, resta_s: 1 }, anteriores: ['cacadores'], chefe_ha: null },
      esperado: { estado_jogador: 'no_ponto', proxima_onda: ['formacao', 'enxame', 'meteoros'], ajudar: false, intensidade: [1, 2] } },
    { titulo: 'boss at half health, not getting hit', jogada: 'dirigir',
      dados: { jogando_s: 120, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 40, abatidos: 2, apareceram: 2, disparos: 160, acertos: 90, movimento: 0.6, amplitude: 0.6, sem_comando_s: 0, triz: 1, onda: { n: 6, tipo: 'chefe', intensidade: 3, resta_s: 8 }, anteriores: ['meteoros', 'formacao'], chefe_ha: 0, chefe_vida: 0.5 },
      esperado: { estado_jogador: 'entediado', proxima_onda: ['cacadores', 'meteoros'], ajudar: false, intensidade: [3, 4] } },
    { titulo: 'still for a long time in a calm wave', jogada: 'dirigir',
      dados: { jogando_s: 30, tiros: 1, mortes: 0, vida: 2, vida_max: 3, sem_dano_s: 23, abatidos: 0, apareceram: 0, disparos: 258, acertos: 0, movimento: 0, amplitude: 0, sem_comando_s: 30, triz: 0, onda: { n: 3, tipo: 'bonus', intensidade: 0, resta_s: 1 }, anteriores: ['respiro', 'enxame'], chefe_ha: null },
      esperado: { estado_jogador: 'distraido', proxima_onda: 'respiro', ajudar: false, intensidade: 0 } },
    { titulo: 'distracted at the start', jogada: 'dirigir',
      dados: { jogando_s: 9, tiros: 0, mortes: 0, vida: 3, vida_max: 3, sem_dano_s: 9, abatidos: 0, apareceram: 7, disparos: 70, acertos: 2, movimento: 0, amplitude: 0, sem_comando_s: 9, triz: 0, onda: { n: 1, tipo: 'enxame', intensidade: 2, resta_s: 3 }, anteriores: [], chefe_ha: null },
      esperado: { estado_jogador: 'distraido', proxima_onda: 'respiro', ajudar: false, intensidade: [0, 1] } },
  ],
};
