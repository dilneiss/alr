// Call the Match — you call an imaginary match out loud and it happens on screen: on every pause Jev decides where
// the ball is, who has possession and the crowd noise; on every passage, the NEW event (pass, shot, GOAL, card, disallowed…).
// To adapt: replace LANCES with the events of your case (meeting: decision, task, deadline; on-call shift: alert, alarm) and
// PARES with the participants. The score only changes in code, from the closed list of events.

// ---------- fictional teams (no real club): art = article ("o Unidos", "a Estrela", "os Tubarões") ----------
const T = (id, nome, art, sigla, cor, cor2, camisa, camisaNome, numero, goleiro) => ({ id, nome, art, sigla, cor, cor2, camisa, camisaNome, numero, goleiro });
const PARES = [
  { id: 'vila-morro', estadio: 'Estádio da Vila',
    casa: T('vila', 'Unidos da Vila', 'o', 'VIL', '#22c55e', '#f8fafc', '#f8fafc', 'branca', '#15803d', '#f97316'),
    visitante: T('morro', 'Atlético do Morro', 'o', 'MOR', '#ef4444', '#111827', '#dc2626', 'vermelha', '#ffffff', '#38bdf8') },
  { id: 'estrela-tubaroes', estadio: 'Arena do Cerrado',
    casa: T('estrela', 'Estrela do Cerrado', 'a', 'EST', '#3b82f6', '#facc15', '#2563eb', 'azul', '#fde047', '#f472b6'),
    visitante: T('tubaroes', 'Tubarões da Baía', 'os', 'TUB', '#f97316', '#0f172a', '#f97316', 'laranja', '#0f172a', '#a78bfa') },
  { id: 'jabuticaba-mandacaru', estadio: 'Estádio do Pomar',
    casa: T('jabuticaba', 'Real Jabuticaba', 'o', 'JAB', '#a855f7', '#f8fafc', '#7e22ce', 'roxa', '#ffffff', '#fde047'),
    visitante: T('mandacaru', 'Mandacaru F.C.', 'o', 'MAN', '#facc15', '#166534', '#facc15', 'amarela', '#14532d', '#0ea5e9') },
  { id: 'pinguins-flamingos', estadio: 'Estádio da Lagoa',
    casa: T('pinguins', 'Pinguins do Sul', 'os', 'PIN', '#e2e8f0', '#0f172a', '#0f172a', 'preta', '#ffffff', '#facc15'),
    visitante: T('flamingos', 'Flamingos da Lagoa', 'os', 'FLA', '#ec4899', '#fdf2f8', '#f472b6', 'rosa', '#ffffff', '#22d3ee') },
];

// ---------- the closed list of events (Jev picks one; the score and the screen come from code) ----------
// weight: 0 = small event (only moves the ball), 1 = event that enters the timeline, 2 = big event (banner, sound, score)
// de: how the event shows up in the list sent to Jev ("GOL do Unidos da Vila")
const LANCES = [
  { id: 'passe', rotulo: 'Pass', icone: '👟', peso: 0, de: 'passe {do}', desc: 'pass, touch or long ball to a teammate, short of a cross into the box: "tocou de lado", "rolou para o camisa 8", "lançamento longo", "tabelinha", "inverteu o jogo", "recuou para o goleiro", "saída de bola"' },
  { id: 'drible', rotulo: 'Dribble', icone: '🌀', peso: 0, de: 'drible {do}', desc: 'dribble or run with the ball past a defender: "lá vai ele", "passou por um, passou por dois", "deu um chapéu", "caneta", "pedalada", "deixou o zagueiro no chão", "arrancou em velocidade"' },
  { id: 'cruzamento', rotulo: 'Cross', icone: '🎯', peso: 0, de: 'cruzamento {do}', desc: 'ball lifted or crossed into the box, no shot yet: "cruzou", "levantou na área", "alçou a bola", "bola na área", "cruzamento rasteiro"' },
  { id: 'chute', rotulo: 'Shot on goal', icone: '🦶', peso: 1, de: 'chute {do}', desc: 'a shot whose outcome the commentator has NOT said yet: "chutou", "bateu", "bateu cruzado", "soltou a bomba", "cabeceou", "finalizou", "emendou de primeira" (without saying whether it went in, went wide or the keeper saved it)' },
  { id: 'defesa', rotulo: 'Keeper save', icone: '🧤', peso: 1, de: 'chute {do} defendido pelo goleiro', desc: 'the keeper SAVED it: "que defesa!", "espalmou", "o goleiro pegou", "segurou firme", "fez milagre", "tirou com a ponta dos dedos", "mandou para escanteio"' },
  { id: 'fora', rotulo: 'Shot wide', icone: '↗️', peso: 1, de: 'chute para fora {do}', desc: 'a shot that did NOT go in and went wide: "pra fora", "por cima do travessão", "raspando a trave", "isolou", "tirou tinta", "quase gol", "por pouco", "passou perto"' },
  { id: 'trave', rotulo: 'Off the woodwork', icone: '🥅', peso: 2, de: 'chute {do} na trave', desc: 'the ball HIT the post or the bar and did not go in: "na trave!", "carimbou o travessão", "explodiu no poste", "acertou o pé da trave"' },
  { id: 'gol', rotulo: 'GOAL', icone: '⚽', peso: 2, de: 'GOL {do}', desc: 'GOAL: the ball WENT IN: "gooool", "é gol", "balançou a rede", "pro fundo do barbante", "tá lá dentro", "no ângulo" (and it went in), "abriu o placar", "empatou", "virou o jogo"' },
  { id: 'anulado', rotulo: 'Goal disallowed', icone: '🚫', peso: 2, de: 'gol {do} ANULADO', desc: 'a GOAL the commentator had just shouted was UNDONE: "não, não, não, impedimento!", "o juiz anulou", "o VAR chamou e anulou o gol", "não valeu", "gol anulado"' },
  { id: 'impedimento', rotulo: 'Offside', icone: '🚩', peso: 1, de: 'impedimento {do}', desc: 'offside given on a move with NO goal shouted: "bandeira levantada", "estava impedido", "o bandeirinha marcou impedimento"' },
  { id: 'falta', rotulo: 'Foul', icone: '🛑', peso: 1, de: 'falta cometida {pelo}', desc: 'foul given by the referee, with NO card: "falta", "derrubou o atacante", "entrada dura", "carrinho por trás", "o juiz marca falta", "falta perigosa na entrada da área"' },
  { id: 'amarelo', rotulo: 'Yellow card', icone: '🟨', peso: 2, de: 'cartão amarelo {para}', desc: 'YELLOW card shown: "o juiz tá mostrando o amarelo", "cartão amarelo", "levou o amarelo", "amarelou o zagueiro"' },
  { id: 'vermelho', rotulo: 'Red card', icone: '🟥', peso: 2, de: 'cartão vermelho {para}', desc: 'RED card or sending off: "cartão vermelho", "expulso", "tá fora do jogo", "segundo amarelo e rua"' },
  { id: 'escanteio', rotulo: 'Corner', icone: '⛳', peso: 1, de: 'escanteio {para}', desc: 'corner given or taken: "escanteio", "tiro de canto", "vai cobrar o escanteio", "saiu pela linha de fundo, é escanteio"' },
  { id: 'penalti', rotulo: 'Penalty', icone: '❗', peso: 2, de: 'pênalti {para}', desc: 'penalty given: "pênalti!", "derrubou dentro da área", "o juiz aponta a marca da cal", "penalidade máxima"' },
  { id: 'substituicao', rotulo: 'Substitution', icone: '🔁', peso: 1, de: 'substituição {no}', desc: 'player substitution: "sai o camisa 7, entra o 19", "vai mexer no time", "troca no time"' },
  { id: 'inicio', rotulo: 'Ball rolling', icone: '📣', peso: 1, de: 'bola rolando', desc: 'the clock starts: "começa o jogo", "rola a bola", "bola rolando", "começa o segundo tempo", "o juiz apita o início"' },
  { id: 'fim', rotulo: 'End of half', icone: '⏱️', peso: 2, de: 'fim do tempo', desc: 'the referee ends the half: "fim do primeiro tempo", "intervalo", "fim de jogo", "acabou", "fim de papo", "termina a partida"' },
  { id: 'nada_novo', rotulo: 'Nothing new', icone: '·', peso: 0, de: '', desc: 'NO new event at the end of the passage: the commentator only describes, comments or rambles, OR repeats and celebrates an event that is ALREADY in lances_ja_registrados ("é gol, é gol, golaço!" with the goal already listed; "que defesa, meu Deus!" with the save already listed)' },
];

// 9 zones of the pitch, always from the point of view of the team with the ball (attacking forward) + "mesma"
const ZONAS = [
  { id: 'def_esq', rotulo: 'defense · left', desc: 'in their own half, on the left side: left-back with the ball deep' },
  { id: 'def_centro', rotulo: 'defense · middle', desc: 'in their own half, through the middle: centre-back or keeper with the ball, goal kick, back pass, playing out from the back' },
  { id: 'def_dir', rotulo: 'defense · right', desc: 'in their own half, on the right side: right-back with the ball deep' },
  { id: 'meio_esq', rotulo: 'midfield · left', desc: 'in midfield, on the left side' },
  { id: 'meio_centro', rotulo: 'midfield', desc: 'in midfield, through the centre: centre circle, kick-off or restart after a goal, holding midfielder, build-up play' },
  { id: 'meio_dir', rotulo: 'midfield · right', desc: 'in midfield, on the right side' },
  { id: 'ata_esq', rotulo: 'attack · left', desc: 'in attack, down the left: left winger, left byline, near the left corner flag' },
  { id: 'area', rotulo: 'in the box', desc: 'inside or on the edge of the OPPONENT box: shot, header, one-on-one with the keeper, penalty, goal' },
  { id: 'ata_dir', rotulo: 'attack · right', desc: 'in attack, down the right: right winger, right byline, near the right corner flag' },
  { id: 'mesma', rotulo: 'same place', desc: 'the passage says nothing new about where the ball is (celebration, remark, card, substitution): the ball stays where it was' },
];

const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };
const parDe = (id) => PARES.find((p) => p.id === id) || PARES[0];
const DO = { o: 'do', a: 'da', os: 'dos', as: 'das' };
const PELO = { o: 'pelo', a: 'pela', os: 'pelos', as: 'pelas' };
const NO = { o: 'no', a: 'na', os: 'nos', as: 'nas' };
// "do Unidos da Vila", "para a Estrela do Cerrado"… (for the screen and for the list sent to Jev)
const frase = (t, forma) => (!t ? '' : forma === 'para' ? `para ${t.art} ${t.nome}` : forma === 'pelo' ? `${PELO[t.art]} ${t.nome}` : forma === 'no' ? `${NO[t.art]} ${t.nome}` : `${DO[t.art]} ${t.nome}`);
const LANCE = Object.fromEntries(LANCES.map((l) => [l.id, l]));

// an already recorded event, in words: "23' GOL do Unidos da Vila (in this passage)"
function lanceEmTexto(l, P) {
  const L = LANCE[l && l.tipo]; if (!L || L.id === 'nada_novo') return null;
  const t = l.time === 'casa' ? P.casa : l.time === 'visitante' ? P.visitante : null;
  const txt = L.de.replace(/\{(do|para|pelo|no)\}/, (_, f) => frase(t, f)).replace(/\s+/g, ' ').trim() || L.rotulo;
  const quando = l.atras === 0 ? 'in this passage' : l.atras === 1 ? 'in the previous passage' : `in the ${Math.min(9, l.atras | 0)} passages before`;
  const min = Number.isFinite(+l.min) ? `${Math.max(1, Math.min(130, l.min | 0))}' ` : '';
  return `${min}${txt}${l.anulado ? ' (later DISALLOWED)' : ''} — ${quando}`;
}

// The state of the move, computed in code (Jev does not infer this well from the list): has the goal of this move already
// been recorded? is there a shot waiting for an outcome? Measured: without this, "é gol é gol é gol" right after the shot
// became "nothing new" (celebration) 54% of the time.
const JOGADA_NOVA = new Set(['inicio', 'passe', 'drible', 'cruzamento', 'chute', 'escanteio', 'penalti', 'falta', 'defesa', 'fora', 'trave', 'impedimento']);
const RESULTADO = new Set(['gol', 'defesa', 'fora', 'trave', 'escanteio', 'impedimento', 'anulado', 'falta', 'penalti']);
function situacaoDaJogada(lances, P) {
  const quando = (l) => (l.atras === 0 ? 'in this passage' : l.atras === 1 ? 'in the previous passage' : `in the ${Math.min(9, l.atras | 0)} passages before`);
  const timeDe = (l) => (l.time === 'casa' ? P.casa : l.time === 'visitante' ? P.visitante : null);
  const ig = lances.map((l) => l.tipo === 'gol' && !l.anulado).lastIndexOf(true);
  if (ig >= 0) {
    const g = lances[ig];
    const depois = lances.slice(ig + 1).some((l) => JOGADA_NOVA.has(l.tipo));
    if (!depois && (g.atras | 0) <= 3) return `the GOAL ${frase(timeDe(g), 'do')} was just recorded (${quando(g)}): repeating or celebrating that goal is nothing_new; undoing that goal ("não, não, impedimento", "anulou") is disallowed`;
  }
  const ic = lances.map((l) => l.tipo === 'chute').lastIndexOf(true);
  if (ic >= 0 && (lances[ic].atras | 0) <= 2 && !lances.slice(ic + 1).some((l) => RESULTADO.has(l.tipo))) {
    return `there is a shot ${frase(timeDe(lances[ic]), 'do')} (${quando(lances[ic])}) still WITHOUT an outcome: if the passage says it went in it is goal; if the keeper saved it, save; if it went wide or "quase", wide; if it hit the woodwork, woodwork`;
  }
  return 'no goal recorded in this move: if the ball goes in ("gol", "é gol", "golaço"), it is a new goal';
}

function estadoDoLance(d) {
  const P = parDe(d.par);
  const lado = (x) => (x === 'casa' ? P.casa.nome : x === 'visitante' ? P.visitante.nome : null);
  const pl = Array.isArray(d.placar) ? d.placar.slice(0, 2).map((n) => Math.max(0, Math.min(99, n | 0))) : [0, 0];
  const brutos = (Array.isArray(d.lances) ? d.lances : []).slice(-8).filter((l) => l && LANCE[l.tipo]);
  const lances = brutos.map((l) => lanceEmTexto(l, P)).filter(Boolean);
  const min = Math.max(0, Math.min(130, d.minuto | 0));
  return {
    partida: `${P.casa.nome} (shirt ${P.casa.camisaNome}) × ${P.visitante.nome} (shirt ${P.visitante.camisaNome})`,
    placar: `${P.casa.nome} ${pl[0] || 0} × ${pl[1] || 0} ${P.visitante.nome}`,
    minuto: `${min || 1}' of the ${d.tempo === 2 ? '2nd' : '1st'} half`,
    posse_atual: lado(d.posse) || 'still unknown',
    narracao_antes: (Array.isArray(d.antes) ? d.antes : []).slice(-3).map((s) => corta(s, 170)).filter(Boolean),
    trecho_atual: corta(d.trecho, 340),
    lances_ja_registrados: lances.length ? lances : ['none yet'],
    situacao: situacaoDaJogada(brutos, P),
  };
}

// ---------- tests: real commentary passages (punctuated, the way the speech recognizer writes them) ----------
const TB = { par: 'vila-morro', placar: [0, 0], minuto: 12, tempo: 1 };
const LJ = (tipo, time, atras, min = 12) => ({ tipo, time, atras, min });
const T_ = (titulo, dados, esperado) => ({ titulo, jogada: 'lance', dados: { ...TB, ...dados }, esperado });
const GOL_AGORA = [LJ('chute', 'casa', 1), LJ('gol', 'casa', 1)];

function opcoesTimes(P, sufixo) {
  return [
    { id: 'casa', desc: `${P.casa.nome} (shirt ${P.casa.camisaNome})${sufixo || ''}` },
    { id: 'visitante', desc: `${P.visitante.nome} (shirt ${P.visitante.camisaNome})${sufixo || ''}` },
  ];
}

export default {
  id: 'narrador-futebol',
  titulo: 'Call the Match',
  emoji: '⚽',
  categoria: 'ao-vivo',
  ordem: 0.7,
  resumo: 'Call an imaginary match and it happens on screen: the ball goes where you say and the goal comes when you shout.',
  descricao: 'You call the match and it happens: on every pause in the speech, a single call decides in ~0.35 s where the ball is, who has possession, the crowd noise and the new event, from a closed list of 19 (pass, shot, save, GOAL, card, offside…). The score belongs to code: it only changes with Jev saying "yes" to "new goal?" and "goal disallowed?", and the same goal never counts twice. To adapt, replace the events with the events of your case: decisions and tasks in a meeting, tickets on a shift, moments of a live stream.',
  marcas: ['imediato', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#22c55e', acento2: '#facc15' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone and call it like on TV: "Rola a bola! Unidos da Vila com a bola, lá vai ele pela esquerda, bateu cruzado… GOOOL!". Then shout "não, não, impedimento!" and watch the score go back.',
  },
  pares: PARES,
  lances: LANCES,
  zonas: ZONAS,
  // measured thresholds (see the tests): below these the screen does not take a chance
  limiar: { lance: 0.55, gol: 0.6, anulou: 0.6, zona: 0.4, posse: 0.55 },
  contexto: {
    jogo: 'live commentary of an imaginary football match, with fictional teams; the commentator talks fast and shouts',
  },
  decisoes: [
    {
      id: 'zona', tipo: 'choice', titulo: 'Ball zone',
      pergunta: 'Where is the ball NOW, at the end of the trecho_atual? The zones are from the point of view of the team with the ball, attacking forward: "defense" is their own half, near their own box; "midfield" is the middle of the pitch; "attack" is near the opponent box. Left and right are also the ball team left and right ("pela esquerda", "lateral esquerdo", "ponta direita"). Use the previous commentary only as context. If the trecho_atual says nothing new about where the ball is, choose mesma.',
      opcoes: ZONAS.map((z) => ({ id: z.id, rotulo: z.rotulo, desc: z.desc })),
    },
    {
      id: 'posse', tipo: 'choice', titulo: 'Ball possession',
      pergunta: 'Which team has the ball NOW, at the end of the trecho_atual? Rules: (1) "lá vai ele", "tocou", "chutou", "gol" with no team named = stays with the team in posse_atual; (2) "roubou a bola", "interceptou", "desarmou", "o goleiro segurou" = possession goes to the other team; (3) corner, foul or penalty FOR a team = the ball belongs to that team. If it cannot be known, indefinido.',
      opcoes: [{ id: 'casa', desc: 'the home team has the ball' }, { id: 'visitante', desc: 'the away team has the ball' }, { id: 'indefinido', desc: 'cannot tell who has the ball' }],
    },
    {
      id: 'emocao', tipo: 'score', titulo: 'Crowd noise',
      pergunta: 'How loud is the crowd NOW, judging by what the trecho_atual says?',
      niveis: [
        { rotulo: 'calm', desc: 'stopped or flat game: sideways pass, ball in midfield, substitution, half-time, commentator remark' },
        { rotulo: 'attentive', desc: 'the team pushes forward, exchanges passes in the attacking half, foul in midfield' },
        { rotulo: 'lively', desc: 'danger: dribble in attack, cross, corner, foul near the box, card, long-range shot' },
        { rotulo: 'on their feet', desc: 'big chance: dangerous shot, hard save, ball off the woodwork, one-on-one with the keeper, penalty, sending off, disallowed goal' },
        { rotulo: 'erupting', desc: 'GOAL ("gooool", "é gol", "balançou a rede") or the commentator at the peak of the shout' },
      ],
    },
    {
      id: 'evento', tipo: 'choice', titulo: 'New event',
      pergunta: 'You are following the LIVE commentary of a football match, passage by passage. What is the most recent NEW event narrated in the trecho_atual (near the END of the passage) that is NOT yet in lances_ja_registrados? Rules: (1) the OUTCOME of an already recorded event is a new event: the shot that went in = goal, the keeper saved it = save, it went wide or "quase" = wide, it hit the woodwork = woodwork; the foul that becomes a card = yellow or red; (2) repeating or celebrating an event already in the list is nothing_new (the situacao says whether the goal of this move was already recorded); (3) if the commentator corrected himself ("gol… não, não, impedimento!"), what he said last counts; (4) "quase", "por pouco", "chance de gol", "perdeu o gol" are NOT a goal; (5) an event said halfway ("o juiz tá mostrando o…" with no card colour) is nothing_new.',
      opcoes: LANCES.map((l) => ({ id: l.id, rotulo: l.rotulo, icone: l.icone, desc: l.desc })),
    },
    {
      id: 'gol', tipo: 'noul', titulo: 'Goal now?', rotulo: 'new goal', icone: '⚽', limiar: 0.6,
      pergunta: 'Did the ball GO IN in the trecho_atual, in a goal that has NOT been recorded yet? YES whenever the commentator shouts or announces the goal: "gol", "gol gol gol", "é gol", "gooool", "golaço", "gol de placa", "tá lá dentro", "entrou", "balançou a rede", "no fundo do barbante", "no ângulo" (and it went in). NO only in these cases: (1) the situacao says the GOAL of this move was just recorded and the passage only repeats, celebrates or says who scored it ("é gol, é gol", "é do Atlético!", "gol do camisa 9", "que golaço"); (2) the ball did not go in: "quase", "por pouco", "chance de gol", "perdeu o gol", "na trave", "pra fora", "o goleiro pegou", "na rede pelo lado de fora"; (3) the commentator undid the goal in the same passage ("gol… não, não, impedimento!").',
    },
    {
      id: 'anulou', tipo: 'noul', titulo: 'Goal disallowed?', rotulo: 'goal disallowed', icone: '🚩', limiar: 0.6,
      pergunta: 'Is the commentator UNDOING the goal that was just recorded? YES whenever, right after the goal, he says it did not count: "não, não, não", "impedimento", "bandeira levantada", "o juiz anulou", "o VAR chamou e anulou", "não vale", "falta no goleiro antes". NO only in these cases: (1) the situacao does NOT say a goal was just recorded; (2) the passage only celebrates or describes the goal; (3) the passage already narrates another event after the goal (restart, new attack).',
    },
    {
      id: 'time', tipo: 'choice', titulo: 'Event team',
      pergunta: 'Which team is the most recent new event of the trecho_atual about? Rule by event type: goal, shot, save, wide, woodwork, pass, dribble, cross, corner, offside and penalty → the team that ATTACKS on the event (whoever shot, even if the other keeper saved it; whoever takes the corner or the penalty); foul and card → the team of the player who COMMITTED the foul or GOT the card; substitution → the team making the change; disallowed goal → the team that lost the goal. "lá vai ele", "tocou", "chutou" with no team named = the team in posse_atual. With no new event, or an event with no team (kick-off, half-time, full-time), choose nenhum.',
      opcoes: [{ id: 'casa', desc: 'the home team' }, { id: 'visitante', desc: 'the away team' }, { id: 'nenhum', desc: 'no new event, or an event with no team' }],
    },
  ],
  jogadas: {
    // on every pause in the speech (passage still open) and on every closed sentence: zone, possession, crowd, new event and team
    lance: {
      estado: (d) => estadoDoLance(d),
      perguntas: (d) => {
        const P = parDe(d.par);
        return [
          { chave: 'zona', decisao: 'zona' },
          { chave: 'posse', decisao: 'posse', opcoes: [...opcoesTimes(P, ' has the ball'), { id: 'indefinido', desc: 'cannot tell who has the ball (stopped ball, contested, nobody named and current possession unknown)' }] },
          { chave: 'emocao', decisao: 'emocao' },
          { chave: 'evento', decisao: 'evento' },
          { chave: 'gol', decisao: 'gol' },
          { chave: 'anulou', decisao: 'anulou' },
          { chave: 'time', decisao: 'time', opcoes: [...opcoesTimes(P), { id: 'nenhum', desc: 'no new event, or an event with no team (kick-off, half-time, full-time)' }] },
        ];
      },
    },
  },
  testes: [
    // punctuated commentary (typed, or the recognizer doing a good job)
    T_('kick-off', { posse: null, minuto: 1, antes: [], trecho: 'Rola a bola! Começa o jogo no Estádio da Vila!', lances: [] }, { evento: 'inicio', gol: false }),
    T_('pass in midfield', { posse: 'casa', antes: ['Rola a bola!'], trecho: 'Unidos da Vila com a bola, toca no meio de campo.', lances: [LJ('inicio', null, 1, 1)] }, { evento: 'passe', posse: 'casa', zona: 'meio_centro', time: 'casa' }),
    T_('there he goes', { posse: 'casa', antes: ['Unidos da Vila com a bola, toca no meio de campo.'], trecho: 'Lá vai ele pela esquerda, passou por um, passou por dois!', lances: [LJ('passe', 'casa', 1)] }, { evento: 'drible', posse: 'casa', zona: ['ata_esq', 'meio_esq'], time: 'casa' }),
    T_('crossed it', { posse: 'casa', antes: ['Lá vai ele pela esquerda, passou por um, passou por dois!'], trecho: 'Chegou na linha de fundo e cruzou na área!', lances: [LJ('drible', 'casa', 1)] }, { evento: 'cruzamento', zona: ['area', 'ata_esq'], time: 'casa' }),
    T_('side-footed shot (open sentence)', { posse: 'casa', antes: ['Chegou na linha de fundo e cruzou na área!'], trecho: 'Dominou no peito e bateu cruzado', lances: [LJ('cruzamento', 'casa', 1)] }, { evento: 'chute', zona: 'area', time: 'casa', gol: false }),
    T_('goal after the shot', { posse: 'casa', antes: ['Dominou no peito e bateu cruzado!'], trecho: 'No cantinho! GOOOOOL! É do Unidos da Vila!', lances: [LJ('cruzamento', 'casa', 2), LJ('chute', 'casa', 1)] }, { gol: true, evento: 'gol', time: 'casa', emocao: 4 }),
    T_('top corner', { posse: 'visitante', antes: ['O Atlético do Morro troca passes na entrada da área.'], trecho: 'Pegou de primeira… no ângulo! Que golaço!', lances: [LJ('passe', 'visitante', 1)] }, { gol: true, evento: 'gol', time: 'visitante', emocao: 4 }),
    T_('into the roof of the net', { posse: 'casa', antes: ['Cobrança de escanteio do Unidos.'], trecho: 'Subiu mais que todo mundo, cabeceou, pro fundo do barbante!', lances: [LJ('escanteio', 'casa', 1)] }, { gol: true, evento: 'gol', time: 'casa' }),
    T_('its in the net', { posse: 'casa', antes: ['Bola na área!'], trecho: 'Cabeçada… TÁ LÁ DENTRO!', lances: [LJ('cruzamento', 'casa', 1)] }, { gol: true, time: 'casa' }),
    T_('away goal with home possession', { posse: 'casa', antes: ['O Unidos perdeu a bola.'], trecho: 'Contra-ataque do Morro, chutou… GOL DO ATLÉTICO DO MORRO!', lances: [] }, { gol: true, time: 'visitante' }),
    T_('second goal after the restart', { placar: [1, 0], minuto: 20, posse: 'visitante', antes: ['Recomeça o Atlético.', 'Perdeu a bola, o Unidos de novo!'], trecho: 'Chutou… GOL! O segundo do Unidos da Vila!', lances: [LJ('gol', 'casa', 3, 14), LJ('inicio', null, 2, 15), LJ('passe', 'casa', 1, 19)] }, { gol: true, evento: 'gol', time: 'casa' }),
    // the same goal narrated again does not count twice
    T_('celebration in the same sentence', { placar: [1, 0], posse: 'casa', antes: ['Bateu cruzado!'], trecho: 'GOOOOL! É GOL! É GOL! Golaço do camisa 10!', lances: [LJ('chute', 'casa', 1), LJ('gol', 'casa', 0)] }, { gol: false, evento: 'nada_novo' }),
    T_('celebration in the next sentence', { placar: [1, 0], posse: 'casa', antes: ['No cantinho! GOOOOOL! É do Unidos da Vila!'], trecho: 'Que golaço! O estádio vem abaixo! Um a zero!', lances: [LJ('chute', 'casa', 2), LJ('gol', 'casa', 1)] }, { gol: false, evento: 'nada_novo' }),
    T_('"é do Atlético!" after the goal', { placar: [0, 1], posse: 'visitante', antes: ['GOOOOOL!'], trecho: 'É do Atlético do Morro!', lances: [LJ('chute', 'visitante', 2), LJ('gol', 'visitante', 1)] }, { gol: false, evento: 'nada_novo' }),
    // the turnaround: the goal is undone
    T_('"não, não, não… impedimento!"', { placar: [1, 0], posse: 'casa', antes: ['Tocou por cima do goleiro… GOOOOL!'], trecho: 'Não, não, não! O bandeirinha levantou a bandeira! Impedimento!', lances: GOL_AGORA }, { anulou: true, evento: 'anulado', gol: false }),
    T_('the VAR disallows it', { placar: [0, 1], posse: 'casa', antes: ['Gol do Atlético do Morro!', 'A torcida vermelha faz festa.'], trecho: 'Mas o VAR chamou o juiz… e o gol foi anulado!', lances: [LJ('gol', 'visitante', 2)] }, { anulou: true, evento: 'anulado' }),
    T_('"não acredito!" is a celebration', { placar: [1, 0], posse: 'casa', antes: ['Bateu cruzado… GOOOOL!'], trecho: 'Não acredito! Que golaço!', lances: GOL_AGORA }, { anulou: false, gol: false }),
    T_('"não pode ser" is a celebration', { placar: [1, 0], posse: 'casa', antes: ['Bateu cruzado… GOOOOL!'], trecho: 'Não pode ser, que pintura de gol!', lances: GOL_AGORA }, { anulou: false, gol: false }),
    T_('"não, o juiz anulou"', { placar: [1, 0], posse: 'casa', antes: ['Bateu cruzado… GOOOOL!'], trecho: 'Não, o juiz anulou!', lances: GOL_AGORA }, { anulou: true }),
    T_('offside with no goal', { posse: 'casa', antes: ['Lançamento para o camisa 9.'], trecho: 'Ele parte sozinho… bandeira levantada, estava impedido.', lances: [LJ('passe', 'casa', 1)] }, { evento: 'impedimento', time: 'casa', anulou: false }),
    // did not go in
    T_('almost a goal', { posse: 'visitante', antes: ['O Morro chega pela direita.'], trecho: 'Chutou… pra fora! Quase gol!', lances: [LJ('passe', 'visitante', 1)] }, { evento: 'fora', time: 'visitante', gol: false }),
    T_('over the bar', { posse: 'casa', antes: ['O Unidos roda a bola.'], trecho: 'Soltou a bomba de longe… por cima do travessão!', lances: [] }, { evento: 'fora', gol: false }),
    T_('missed chance', { posse: 'casa', antes: ['O Unidos chega.'], trecho: 'Que chance de gol perdida! Na cara do goleiro e isolou!', lances: [] }, { evento: 'fora', gol: false }),
    T_('off the woodwork', { posse: 'visitante', antes: ['O Morro avança.'], trecho: 'Bateu colocado… NA TRAVE! Carimbou o poste!', lances: [] }, { evento: 'trave', time: 'visitante', emocao: [3, 4], gol: false }),
    T_('save', { posse: 'visitante', antes: ['Chutou o camisa 9 do Morro!'], trecho: 'Que defesa! O goleiro voou e espalmou!', lances: [LJ('chute', 'visitante', 1)] }, { evento: 'defesa', time: 'visitante', gol: false }),
    T_('the keeper held it', { posse: 'casa', antes: ['O Unidos tenta pela direita.'], trecho: 'Chutou fraquinho, o goleiro segurou firme.', lances: [] }, { evento: 'defesa', time: 'casa', posse: 'visitante' }),
    // referee
    T_('foul', { posse: 'casa', antes: ['O Unidos sai jogando.'], trecho: 'Falta dura no meio de campo, entrada por trás do zagueiro do Atlético.', lances: [] }, { evento: 'falta', time: 'visitante' }),
    T_('"o juiz tá mostrando o amarelo"', { posse: 'casa', antes: ['Falta dura no meio de campo, entrada por trás do zagueiro do Atlético.'], trecho: 'O juiz tá mostrando o amarelo para o camisa 4.', lances: [LJ('falta', 'visitante', 1)] }, { evento: 'amarelo', time: 'visitante' }),
    T_('yellow together with the foul', { posse: 'casa', antes: ['O camisa 10 do Unidos arranca.'], trecho: 'Derrubou o camisa 10 e o juiz já puxa o amarelo pro zagueiro do Morro!', lances: [LJ('drible', 'casa', 1)] }, { evento: 'amarelo', time: 'visitante' }),
    T_('yellow after the home foul', { posse: 'visitante', antes: ['Falta dura do volante do Unidos!'], trecho: 'O juiz tá mostrando o amarelo!', lances: [LJ('falta', 'casa', 1)] }, { evento: 'amarelo', time: 'casa' }),
    T_('red card', { posse: 'visitante', antes: ['O Morro puxa o contra-ataque.'], trecho: 'Entrada criminosa! É vermelho direto! Expulso o volante do Unidos!', lances: [] }, { evento: 'vermelho', time: 'casa' }),
    T_('corner', { posse: 'visitante', antes: ['Chutou o Morro.'], trecho: 'A bola desviou na zaga e saiu: escanteio para o Atlético do Morro.', lances: [LJ('chute', 'visitante', 1)] }, { evento: 'escanteio', time: 'visitante' }),
    T_('penalty', { posse: 'casa', antes: ['O camisa 9 do Unidos invade a área.'], trecho: 'Derrubou dentro da área! Pênalti! O juiz aponta a marca da cal!', lances: [LJ('drible', 'casa', 1)] }, { evento: 'penalti', time: 'casa', emocao: [3, 4] }),
    T_('substitution', { posse: 'casa', antes: ['Bola fora.'], trecho: 'Vai mexer o Unidos da Vila: sai o camisa 7, entra o 19.', lances: [] }, { evento: 'substituicao', time: 'casa', emocao: [0, 1] }),
    T_('end of the 1st half', { minuto: 45, posse: 'casa', antes: ['O Unidos toca no meio.'], trecho: 'Apita o árbitro: fim do primeiro tempo!', lances: [] }, { evento: 'fim', time: 'nenhum' }),
    // game going on
    T_('commentator remark', { posse: 'casa', antes: ['O Unidos toca no meio.'], trecho: 'Que partida, hein, torcedor! O estádio está lotado hoje.', lances: [LJ('passe', 'casa', 1)] }, { evento: 'nada_novo', zona: 'mesma', emocao: [0, 1], gol: false }),
    T_('stole the ball', { posse: 'casa', antes: ['O Unidos toca no meio.'], trecho: 'Roubou a bola o volante do Atlético do Morro e sai em velocidade!', lances: [LJ('passe', 'casa', 1)] }, { posse: 'visitante' }),
    T_('Estrela plays out from the back (another matchup)', { par: 'estrela-tubaroes', posse: null, antes: [], trecho: 'A Estrela do Cerrado sai jogando pela direita.', lances: [] }, { posse: 'casa' }),
    T_('yellow for the Tubarões', { par: 'estrela-tubaroes', posse: 'casa', antes: ['A Estrela do Cerrado ataca.'], trecho: 'O camisa 8 dos Tubarões levou o amarelo por reclamação.', lances: [] }, { evento: 'amarelo', time: 'visitante' }),
    T_('card said halfway', { posse: 'casa', antes: ['Falta dura no meio de campo.'], trecho: 'o juiz tá mostrando o', lances: [LJ('falta', 'visitante', 1)] }, { evento: 'nada_novo' }),
    // the way the speech recognizer writes it: lowercase, no punctuation
    T_('voice: "bateu cruzado gol"', { posse: 'casa', antes: ['lá vai ele pela esquerda passou por um'], trecho: 'bateu cruzado gol', lances: [LJ('drible', 'casa', 1)] }, { gol: true, time: 'casa' }),
    T_('voice: "é gol é gol é gol"', { posse: 'visitante', antes: ['chutou o morro'], trecho: 'é gol é gol é gol', lances: [LJ('chute', 'visitante', 1)] }, { gol: true, time: 'visitante' }),
    T_('voice: "é gol" again, already recorded', { placar: [0, 1], posse: 'visitante', antes: ['chutou o morro gol'], trecho: 'é gol é gol é gol', lances: [LJ('chute', 'visitante', 1), LJ('gol', 'visitante', 1)] }, { gol: false, evento: 'nada_novo' }),
    T_('voice: "golaço"', { posse: 'casa', antes: ['pegou de primeira'], trecho: 'golaço', lances: [LJ('chute', 'casa', 1)] }, { gol: true }),
    T_('voice: "gol de placa"', { posse: 'casa', antes: ['driblou o goleiro'], trecho: 'gol de placa', lances: [LJ('drible', 'casa', 1)] }, { gol: true, evento: 'gol' }),
    T_('voice: "entrou"', { posse: 'visitante', antes: ['bateu o pênalti'], trecho: 'entrou', lances: [LJ('penalti', 'visitante', 2), LJ('chute', 'visitante', 1)] }, { gol: true }),
    T_('voice: "não não não impedimento"', { placar: [1, 0], posse: 'casa', antes: ['tocou por cima do goleiro gol'], trecho: 'não não não impedimento', lances: [LJ('gol', 'casa', 1)] }, { anulou: true }),
    T_('voice: "não não", still talking', { placar: [1, 0], posse: 'casa', antes: ['bateu cruzado gol'], trecho: 'não não', lances: GOL_AGORA }, { anulou: true }),
    T_('voice: "gol mas o juiz anulou" in the same sentence', { posse: 'casa', antes: ['chutou'], trecho: 'gol mas o juiz anulou', lances: [LJ('chute', 'casa', 1)] }, { evento: 'anulado', gol: false }),
    T_('voice: "pra fora"', { posse: 'casa', antes: ['bateu'], trecho: 'pra fora', lances: [LJ('chute', 'casa', 1)] }, { evento: 'fora', gol: false }),
    T_('voice: "quase gol"', { posse: 'casa', antes: ['bateu'], trecho: 'quase gol', lances: [LJ('chute', 'casa', 1)] }, { evento: 'fora', gol: false }),
    T_('voice: "que chance de gol"', { posse: 'visitante', antes: ['o morro chega'], trecho: 'que chance de gol', lances: [] }, { gol: false }),
    T_('voice: "que defesa"', { posse: 'visitante', antes: ['soltou a bomba'], trecho: 'que defesa', lances: [LJ('chute', 'visitante', 1)] }, { evento: 'defesa', gol: false }),
    T_('voice: "o goleiro pegou"', { posse: 'casa', antes: ['cabeceou'], trecho: 'o goleiro pegou', lances: [LJ('chute', 'casa', 1)] }, { evento: 'defesa', posse: 'visitante' }),
    T_('voice: "pênalti pênalti"', { posse: 'visitante', antes: ['entrou na área o morro'], trecho: 'pênalti pênalti', lances: [LJ('drible', 'visitante', 1)] }, { evento: 'penalti', time: 'visitante' }),
    T_('voice: "bola rolando"', { minuto: 0, posse: null, antes: [], trecho: 'bola rolando começa o jogo', lances: [] }, { evento: 'inicio' }),
  ],
};
