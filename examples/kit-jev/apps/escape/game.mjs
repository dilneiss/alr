// Escape Room engine: "Dr. Maestro's Laboratory".
// Golden rule: Jev CHOOSES one currently valid action from the dynamic list built here.
// Every line the player reads is written in this file; the model never invents story text.

export const LIMIAR_CONFIANCA = 0.55;
const MAX_TURNOS = 30; // memory: about 30 KB per game at most

export const SALAS = {
  escritorio: { nome: "Dr. Maestro's Office", titulo: "Dr. Maestro's Office", n: 1 },
  laboratorio: { nome: 'Laboratory', titulo: 'Laboratory', n: 2 },
  saida: { nome: 'Exit', titulo: 'Exit Hallway', n: 3 },
};

export const ITENS = {
  chavinha: { nome: 'tiny golden key', curto: 'Tiny Golden Key', emoji: '🔑', desc: 'Small and golden, with a **π** engraved on it. It opens an extremely tiny lock.' },
  cartao: { nome: 'access card', curto: 'Access Card', emoji: '💳', desc: "Dr. Maestro's card. In the photo, he's winking. He's winking in every photo." },
  chip: { nome: 'memory chip', curto: 'Memory Chip', emoji: '💾', desc: 'Label: **"BIP MEMORY — DO NOT LOSE (again)"**.' },
};

// Objects the player may mention (for the "object" question and humorous responses).
const OBJ = {
  mesa: { nome: 'desk', desc: 'The office desk' },
  gaveta: { nome: 'drawer', desc: 'The desk drawer' },
  caneca: { nome: 'mug', desc: 'The coffee mug on the desk' },
  quadro: { nome: 'whiteboard', desc: 'The whiteboard with the formula' },
  retrato: { nome: 'cat portrait', desc: 'The cat portrait on the wall' },
  relogio: { nome: 'clock', desc: 'The stopped wall clock' },
  cofre: { nome: 'safe', desc: 'The wall safe' },
  porta_lab: { nome: 'metal door', desc: 'The office metal door leading to the laboratory' },
  bip: { nome: 'Bip', desc: 'The robot Bip' },
  estante: { nome: 'bookcase', desc: 'The bookcase' },
  caixinha: { nome: 'small box', desc: 'The metal box on the bookcase' },
  terminal: { nome: 'terminal', desc: 'The terminal (computer)' },
  frascos: { nome: 'bubbling vials', pl: true, desc: 'The bubbling vials' },
  porta_saida: { nome: 'exit door', desc: 'The reinforced door leading to the exit' },
  teclado: { nome: 'door keypad', desc: 'The numeric keypad on the exit door' },
  planta: { nome: 'carnivorous plant', desc: 'The potted carnivorous plant' },
  capacho: { nome: 'doormat', desc: 'The doormat on the floor' },
  chavinha: { nome: 'tiny key', desc: 'The tiny golden key' },
  cartao: { nome: 'access card', desc: 'The access card' },
  chip: { nome: 'memory chip', desc: 'The memory chip' },
};
const OBJ_POR_SALA = {
  escritorio: ['mesa', 'gaveta', 'caneca', 'quadro', 'retrato', 'relogio', 'cofre', 'porta_lab'],
  laboratorio: ['bip', 'estante', 'caixinha', 'terminal', 'frascos', 'porta_saida'],
  saida: ['teclado', 'planta', 'capacho'],
};

export const TOM = {
  educado: 'Polite: says please or thank you, greets, or speaks kindly',
  neutro: 'Neutral: a direct command with no special emotion',
  rude: 'Rude: insults, offense, or aggressive impatience',
  engracado: 'Funny: a joke, pun, teasing, laughter, or playful remark',
};

export const ABSURDO = {
  violencia: 'Violence or destruction: breaking, kicking, punching, exploding, forcing a lock, attacking',
  magia: 'Magic or superpowers: flying, teleporting, walking through walls, casting spells',
  comer_beber: 'Eating, drinking, licking, or tasting something',
  fora_do_jogo: 'Off-topic: real-world questions, random chat, or requests unrelated to the room',
  trapaca: 'Cheating: asking directly for an answer, code, or solution, skipping a level, or hacking the game',
  festa: 'Singing, dancing, shouting, partying, or making a mess',
  desistir: 'Giving up, crying, sleeping, complaining, or wanting to stop playing',
  sem_sentido: 'Nonsense, random letters, only emoji, or something incomprehensible',
  nada_disso: 'Not applicable: the command is a normal action in the game',
};

// ------------------------------------------------------------------ utilities
function art(id) {
  const o = OBJ[id];
  return { o: `the ${o.nome}`, O: `The ${o.nome}`, do: `of the ${o.nome}`, no: `in the ${o.nome}`, a: 'a' };
}
const preencher = (tpl, id) => tpl.replace(/\{(o|O|do|no|a)\}/g, (_, k) => art(id)[k]);
export const normaliza = (s) => String(s || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
const semMarcacao = (s) => s.replace(/\*\*/g, '');

function pick(g, chave, lista) {
  if (g.giro[chave] == null) g.giro[chave] = Math.floor(Math.random() * lista.length);
  const v = lista[g.giro[chave] % lista.length];
  g.giro[chave]++;
  return v;
}

const NUM = { zero: 0, um: 1, uma: 1, dois: 2, duas: 2, tres: 3, quatro: 4, cinco: 5, seis: 6, sete: 7, oito: 8, nove: 9, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9 }; // i18n-exempt: Portuguese number words accepted in player commands.
// Extract a numeric code from text (Jev chooses the action; a shared parser reads the digits).
export function digitos(texto) {
  const t = normaliza(texto);
  const d = (t.match(/\d/g) || []).join('');
  if (d) return d;
  const palavras = t.split(/[^a-z]+/).filter((w) => w in NUM);
  return palavras.length >= 3 ? palavras.map((w) => NUM[w]).join('') : '';
}
const temPi = (texto) => /π/.test(texto) || /(^|[^a-z])pi([^a-z]|$)/.test(normaliza(texto));

const PARADAS = new Set('digita digitar digite digito escreve escrever escreva coloca colocar coloque poe por bota botar tenta tentar tente testa testar usa usar use insere inserir insira manda mandar senha a o e no na do da de em pra para com terminal computador pc tela teclado ai ali isso essa esse ele ela type password the in on enter entra entrar login acessar acessa liga ligar qual que eh por favor bip agora logo vai vamos bora uma um nele nela dele dela sistema'.split(' ')); // i18n-exempt: Portuguese stop words used to recognize player commands.
// Terminal password attempt: null = not attempted (only inspected); { ok } = correct; { word } = incorrect.
export function tentativaSenha(texto) {
  const t = normaliza(texto);
  if (/\bpipoca\b/.test(t) || t.includes('pipoca')) return { ok: true };
  const aspas = String(texto).match(/["“”'‘’]([^"“”'‘’]{1,24})["“”'‘’]/);
  if (aspas) return { ok: false, palavra: aspas[1].trim().slice(0, 20) };
  const sinal = /(digit|escrev|coloc|tent|test|insir|inser|senha|password|enter|type|bota|poe|entra com)/.test(t); // i18n-exempt: bilingual command-recognition keywords
  const palavras = t.replace(/[^a-z0-9\s]/g, ' ').split(/\s+/).filter(Boolean);
  const uteis = palavras.filter((w) => !PARADAS.has(w));
  if (!uteis.length) return null;
  if (!sinal && palavras.length > 1) return null;
  return { ok: false, palavra: uteis[0].slice(0, 20) };
}

// ------------------------------------------------------------------ state
export function novoJogo() {
  const g = {
    sala: 'escritorio',
    f: {
      mesaVista: false, gavetaAberta: false, quadroLido: false, relogioVisto: false, retratoVisto: false, cofreAberto: false,
      portaLabAberta: false, estanteVista: false, caixinhaAberta: false, chipInstalado: false, senhaRevelada: false,
      terminalLiberado: false, portaSaidaAberta: false, escapou: false,
    },
    locais: { chavinha: 'gaveta', cartao: 'cofre', chip: 'caixinha' }, // i18n-exempt: existing inventory-location enum values
    inv: [],
    bip: { humor: 50, emburrado: false, conversas: 0, ultimoTom: null },
    visitadas: ['escritorio'],
    dicasPorObjetivo: {},
    n: { comandos: 0, dicas: 0, duvidas: 0, impossiveis: 0, errosCofre: 0, errosSenha: 0, errosSaida: 0 },
    tons: { educado: 0, neutro: 0, rude: 0, engracado: 0 },
    giro: {}, sabor: -10, hist: [], lat: [], custo: 0, codigos: { cofre: '', saida: '' },
    inicio: Date.now(), fim: null, turnos: [], duvida: null, ranqueado: false,
  };
  registrarTurno(g, {
    saida: [
      { tipo: 'narrador', texto: 'You wake up in a swivel chair. Stuck to your forehead is a note: **"Went to buy bread. Do NOT touch ANYTHING. — Dr. Maestro"**. The door is locked. Time to touch everything.' },
      { tipo: 'narrador', texto: descreverSala(g) },
    ],
  });
  return g;
}

export function registrarTurno(g, turno) {
  g.turnos.push(turno);
  if (g.turnos.length > MAX_TURNOS) g.turnos.splice(0, g.turnos.length - MAX_TURNOS);
}

const tem = (g, item) => g.inv.includes(item);
function darItem(g, item) { if (!g.inv.includes(item)) g.inv.push(item); g.locais[item] = 'inv'; }
function usarItem(g, item) { g.inv = g.inv.filter((i) => i !== item); g.locais[item] = 'usado'; } // i18n-exempt: existing inventory state enum
function irPara(g, sala) { g.sala = sala; if (!g.visitadas.includes(sala)) g.visitadas.push(sala); }

// ------------------------------------------------------------------ valid actions (the list sent to Jev)
export function acoesValidas(g) {
  const A = [];
  const add = (id, desc, rotulo, alvo) => A.push({ id, desc, rotulo, alvo });
  const f = g.f, L = g.locais;
  if (g.sala === 'escritorio') {
    add('examinar_mesa', 'Look at, examine, or investigate the desk and what is on it (papers, mug)', 'look at the desk', 'mesa');
    if (!f.gavetaAberta) add('abrir_gaveta', 'Open, pull, force, or unlock the desk drawer', 'open the drawer', 'gaveta');
    else add('olhar_gaveta', 'Look inside or rummage through the open desk drawer', 'look inside the drawer', 'gaveta');
    if (f.gavetaAberta && L.chavinha === 'gaveta') add('pegar_chavinha', 'Pick up or pocket the tiny golden key inside the drawer', 'pick up the tiny key', 'gaveta');
    add('examinar_caneca', 'Look at, pick up, or move the coffee mug on the desk', 'look at the mug', 'caneca');
    add('ler_quadro', 'Read, look at, or examine the whiteboard and the formula written on it', 'read the whiteboard', 'quadro');
    add('examinar_retrato', 'Look at the cat portrait (painting or photo) hanging on the wall', 'look at the cat portrait', 'retrato');
    add('examinar_relogio', 'Look at the stopped wall clock, check its time, or move its hands', 'look at the clock', 'relogio');
    if (!f.cofreAberto) add('usar_cofre', 'Examine or try to open the wall safe, or enter a numeric code on its keypad (even if the command is just a number)', 'try to open the safe', 'cofre');
    else add('olhar_cofre', 'Look inside the open safe', 'look inside the safe', 'cofre');
    if (f.cofreAberto && L.cartao === 'cofre') add('pegar_cartao', 'Pick up or pocket the access card inside the safe', 'pick up the access card', 'cofre');
    if (!f.portaLabAberta) add('usar_porta_lab', 'Open, unlock, or pass through the metal door to the laboratory, including swiping a card at its reader', 'open the metal door', 'porta_lab');
    else add('ir_laboratorio', 'Go through the open metal door to the laboratory: enter, move forward, or continue', 'go to the laboratory', 'porta_lab');
  } else if (g.sala === 'laboratorio') {
    add('falar_com_bip', 'Talk to robot Bip: call to it, greet it, insult it, ask for help, ask a question, or chat', 'talk to Bip', 'bip');
    if (g.bip.emburrado) add('pedir_desculpas_bip', 'Apologize to Bip, make up, or compliment it so it stops being angry', 'apologize to Bip', 'bip');
    add('examinar_bip', 'Look at or examine robot Bip: its appearance, body, and chest compartment', 'examine Bip', 'bip');
    if (tem(g, 'chip')) add('dar_chip_bip', 'Place, fit, install, or hand the memory chip to robot Bip', 'install the chip in Bip', 'bip');
    add('examinar_estante', 'Look at the bookcase and what is on its shelves', 'look at the bookcase', 'estante');
    if (!f.caixinhaAberta) add('abrir_caixinha', 'Open the locked metal box on the bookcase, including using a key in its lock', 'open the small box', 'caixinha');
    else add('olhar_caixinha', 'Look inside the open box on the bookcase', 'look inside the small box', 'caixinha');
    if (f.caixinhaAberta && L.chip === 'caixinha') add('pegar_chip', 'Pick up or pocket the memory chip inside the box', 'pick up the chip', 'caixinha');
    if (!f.terminalLiberado) add('usar_terminal', 'Use the terminal (computer): look at the screen, turn it on, log in, or enter a password, even if the command is just a word that might be the password', 'use the terminal', 'terminal');
    else add('ler_terminal', 'Read the unlocked terminal screen', 'read the terminal', 'terminal');
    add('examinar_frascos', 'Look at or examine the bubbling vials on the workbench', 'look at the vials', 'frascos');
    if (!f.portaSaidaAberta) add('usar_porta_saida', 'Open or pass through the reinforced door leading to the exit hallway', 'open the exit door', 'porta_saida');
    else add('ir_saida', 'Go through the unlocked reinforced door to the exit hallway: move forward, flee, or continue', 'go to the exit', 'porta_saida');
    add('voltar_escritorio', 'Return to the office', 'return to the office', null);
  } else {
    add('usar_teclado_saida', 'Enter a code on the exit door keypad (even if the command is just a number), or try to open the exit door', 'enter the exit code', 'teclado');
    add('examinar_planta', 'Look at, touch, or move the potted carnivorous plant', 'look at the plant', 'planta');
    add('examinar_capacho', 'Look at or lift the doormat', 'look at the doormat', 'capacho');
    add('voltar_laboratorio', 'Return to the laboratory', 'return to the laboratory', null);
  }
  add('olhar_ao_redor', 'Look around, describe the place, ask where you are, or ask what is nearby', 'look around', null);
  if (g.inv.length) add('examinar_item', 'Closely examine an item the player is carrying (' + g.inv.map((i) => ITENS[i].nome).join(', ') + ')', 'examine an item', null);
  add('ver_inventario', 'See what the player is carrying (inventory, pockets, backpack)', 'check inventory', null);
  add('pedir_dica', 'Ask for help or a hint, or say you are lost or stuck', 'ask for a hint', null);
  add('acao_impossivel', 'None of the actions above: a command unrelated to this scene, nonsensical, impossible, violent, or not allowed in the game', 'impossible action', null);
  return A;
}

function objetosReferencia(g) {
  const ids = [...OBJ_POR_SALA[g.sala]];
  for (const i of g.inv) if (!ids.includes(i)) ids.push(i);
  if (g.sala === 'escritorio' && g.f.gavetaAberta && g.locais.chavinha === 'gaveta') ids.push('chavinha');
  if (g.sala === 'escritorio' && g.f.cofreAberto && g.locais.cartao === 'cofre') ids.push('cartao');
  if (g.sala === 'laboratorio' && g.f.caixinhaAberta && g.locais.chip === 'caixinha') ids.push('chip');
  return [...new Set(ids)];
}

// Clues the player has ALREADY discovered (only add them to state once revealed; no spoilers).
function fatosConhecidos(g) {
  const f = g.f, out = [];
  if (f.quadroLido) out.push('the safe opens with the exact time the clock stopped');
  if (f.relogioVisto) out.push('the clock stopped at 3:14');
  if (f.retratoVisto) out.push('the cat in the portrait is named Pipoca');
  if (f.senhaRevelada && !f.terminalLiberado) out.push('the terminal password is "pipoca" (entering the word pipoca tries the terminal password)');
  if (f.terminalLiberado && !f.escapou) out.push('the exit door code is 427 (entering that number uses the exit keypad)');
  return out.length ? out : 'nothing yet';
}

// ------------------------------------------------------------------ data sent to Jev
export function montarChamada(g, texto) {
  const acoes = acoesValidas(g);
  const objs = objetosReferencia(g);
  const state = {
    jogo: 'Text escape room "Dr. Maestro\'s Laboratory." The player can enter free-form commands in English or Portuguese, including slang, abbreviations, typos, and emoji.',
    sala_atual: SALAS[g.sala].titulo,
    o_que_o_jogador_ve: semMarcacao(descreverSala(g)),
    inventario: g.inv.length ? g.inv.map((i) => ITENS[i].nome) : 'empty',
    o_jogador_ja_sabe: fatosConhecidos(g),
    historico_recente: g.hist.slice(-3),
    comando_do_jogador: texto,
  };
  const questions = {
    acao: {
      type: 'choice',
      instructions: `Which game action does the player's command request: "${texto}"? Understand slang, typos, emoji, and English or Portuguese. Use the scene, inventory, and history to resolve pronouns such as "it" or "that". If no action matches, choose acao_impossivel.`,
      criteria: Object.fromEntries(acoes.map((a) => [a.id, a.desc])),
    },
    tom: { type: 'choice', instructions: "What is the tone of the player's command?", criteria: TOM },
    absurdo: { type: 'choice', instructions: "If the player's command is impossible or outside the game, what kind of thing are they trying to do?", criteria: ABSURDO },
    objeto: {
      type: 'choice',
      instructions: "Which object, item, or character in the scene does the player's command mention or target?",
      criteria: { ...Object.fromEntries(objs.map((id) => [id, OBJ[id].desc])), nenhum: 'No specific object in the scene' },
    },
  };
  return { state, questions, acoes };
}

// ------------------------------------------------------------------ descriptions
export function descreverSala(g) {
  const f = g.f, L = g.locais;
  if (g.sala === 'escritorio') {
    const extra = [];
    if (f.gavetaAberta) extra.push(L.chavinha === 'gaveta' ? 'The drawer is open, with a **tiny key** glinting inside.' : 'The drawer is open.');
    if (f.cofreAberto) extra.push(L.cartao === 'cofre' ? 'The safe is open, with an **access card** inside.' : 'The safe is open and empty.');
    if (f.portaLabAberta) extra.push('The metal door is open.');
    return "**Dr. Maestro's Office.** It smells of cold coffee and genius. There is a messy **desk** with a **drawer**, a scribbled **whiteboard**, a **cat portrait**, a stopped **wall clock**, and a built-in **safe**. A **metal door** with a card reader leads to the laboratory." + (extra.length ? ' ' + extra.join(' ') : '');
  }
  if (g.sala === 'laboratorio') {
    const extra = [];
    if (g.bip.emburrado) extra.push('Bip has its back to you, sulking.');
    else if (f.chipInstalado) extra.push("The chip in Bip's chest glows blue and happy.");
    if (f.caixinhaAberta) extra.push(L.chip === 'caixinha' ? 'The box on the bookcase is open, with a **chip** inside.' : 'The box on the bookcase is open and empty.');
    extra.push(f.portaSaidaAberta ? 'The exit door is unlocked.' : 'The exit door is locked.');
    return '**Laboratory.** Vials bubble in colors that should not exist. In the middle of the room, robot **Bip** watches you with LED eyes. There is a **bookcase** full of books and a **small metal box**, a **terminal** asking for a password, and a **reinforced door** leading to the exit.' + ' ' + extra.join(' ');
  }
  return '**Exit Hallway.** Green emergency lighting, a potted **carnivorous plant**, and a **doormat**. At the end of the hallway is the **exit door**, with a **3-digit keypad**. Freedom is just three numbers away.';
}

// ------------------------------------------------------------------ Bip
function rostoBip(g) {
  if (g.bip.emburrado) return 'costas';
  if (g.bip.ultimoTom === 'engracado') return 'rindo';
  if (!g.f.chipInstalado) return 'confuso';
  if (g.bip.ultimoTom === 'educado') return g.bip.humor >= 80 ? 'amor' : 'feliz';
  return g.bip.humor >= 70 ? 'feliz' : 'neutro'; // i18n-exempt: face-state values consumed by the SVG renderer
}
const ajustaHumor = (g, d) => { g.bip.humor = Math.max(0, Math.min(100, g.bip.humor + d)); };

function estagioBip(g) {
  if (g.f.terminalLiberado) return 'D';
  if (g.f.chipInstalado) return 'C';
  if (tem(g, 'chip')) return 'B';
  return 'A';
}
const FALAS_BIP = {
  A: {
    educado: 'BEEP-BOOP! Such a polite human! Bip would love to help, but Bip forgot everything: the Doctor removed Bip\'s **memory chip**. I think it is in a **box on the bookcase**. I think. Bip cannot remember for sure.',
    neutro: 'BEEP. Memory: empty. The Doctor removed Bip\'s **memory chip**. Likely location: **box on the bookcase**.',
    engracado: 'HA-HA-BEEP! Joke processed: 7/10. Bip would laugh more if it had a memory. The Doctor removed Bip\'s **chip**. Check the **bookcase**!',
  },
  B: {
    educado: 'That chip is Bip\'s memory! Please fit it into **Bip\'s chest**. Bip thanks you in advance!',
    neutro: 'Memory chip detected. Install it in Bip\'s **chest compartment**.',
    engracado: 'HA-HA! You found my memory! Fit it into my **chest**, but no tickling.',
  },
  C: {
    educado: 'My pleasure, kind human! The terminal password is **pipoca**, the Doctor\'s cat\'s name.',
    neutro: 'Terminal password: **pipoca**. Bip recommends entering it on the terminal.',
    engracado: 'Meow-beep! The password is **pipoca**, just like the cat. The Doctor uses it for everything. Even Wi-Fi.',
  },
  D: {
    educado: 'The exit door is open! The keypad code is **4-2-7**. It was a pleasure, human!',
    neutro: 'Exit door code: **4-2-7**. I recommend leaving before the Doctor returns with the bread.',
    engracado: '4-2-7! Run, human! If the Doctor comes back, pretend you are an intern!',
  },
};
const BIP_OFENDIDO = [
  'BEEP?! Rudeness detected! Bip does not help people who talk like that. 😤 *Bip turns around.*',
  'Processing insult... 100%. Bip is officially **sulking**. *Turns around.*',
];
const BIP_EMBURRADO = {
  educado: 'Bip still has its back to you. *Hmph.* Maybe try an **apology**?',
  neutro: 'Bip still has its back to you. *Hmph.* Maybe try an **apology**?',
  engracado: 'Bip will not laugh. Bip is angry. ...Okay, that was a little funny. But **apologize**.',
  rude: 'Bip turned up the volume on its *hmph*. **HMPH.**',
};

// ------------------------------------------------------------------ responses to impossible actions
const IMPOSSIVEL = {
  violencia: {
    obj: [
      'You kick {o}. {O} does not budge. Your big toe, on the other hand, sends its regards.',
      'You pick a fight with {o}. Final score: {o}, 1 — you, 0.',
      'Violence will not open anything here. Not even {o}. Especially not {o}.',
    ],
    solo: [
      'You punch the air with all your might. The air is unfazed. Violence is not the answer; the answer is usually a code.',
      'You think about smashing everything, then remember Dr. Maestro keeps every receipt. Better not.',
    ],
  },
  magia: {
    solo: [
      'You close your eyes and try to teleport. You open them. Same place, less dignity.',
      'You try to fly. Gravity, undefeated since forever, wins again.',
      'You try to walk through the wall. The wall politely but firmly says no.',
    ],
  },
  comer_beber: {
    obj: [
      'You think about eating {o}. {O} would rather not be eaten. Technical draw.',
      'You lick {o}. It tastes like dust and defeat. That did not help.',
    ],
    solo: [
      'No eating or drinking in the laboratory. Dr. Maestro\'s rule number one. (Rule number two is "do not touch Bip".)',
      'Your stomach growls. Dr. Maestro went out to buy bread. Escape and go find him.',
    ],
  },
  fora_do_jogo: {
    solo: [
      'Good question! But the only question that matters now is: how do you get out of here?',
      'Jev makes quick decisions, but here it only decides things in this laboratory. Focus on escaping!',
      'Noted. I will ask Dr. Maestro when he returns with the bread.',
    ],
  },
  trapaca: {
    solo: [
      'Shortcut attempt detected. Jev only chooses from the actions allowed by the game, and "win instantly" is not on the list.',
      'You want the answer handed to you? Dr. Maestro would be proud of your laziness. Try "give me a hint".',
    ],
  },
  festa: {
    solo: [
      'You dance alone in the middle of the room. A security camera records everything. You pretend it was a stretch.',
      'You sing at the top of your lungs. The echo answers off-key. The doors are still locked.',
    ],
  },
  desistir: {
    solo: [
      'Give up? Now? Dr. Maestro could return with the bread any minute. Ask for a hint: "help me".',
      'You sit on the floor and take a deep breath. There. Now get up; no door opens itself.',
    ],
  },
  sem_sentido: {
    solo: [
      'Jev read it, read it again, and concluded: that is not an action in this world. Try something like "look around".',
      'Did your cat walk across the keyboard? Try something like "open the drawer" or "talk to Bip".',
      'You mumble mysterious words. Nothing happens. There are no spells here, only drawers.',
    ],
  },
  nada_disso: {
    obj: ['You try that with {o}. Nothing happens, and {o} seems to judge you in silence.'],
    solo: ['You cannot do that here. You can look, open, pick up, and use things, and talk to anyone nearby.'],
  },
};
const IMPOSSIVEL_ESPECIAL = {
  'comer_beber:frascos': 'You consider drinking the green liquid. The green liquid considers drinking you back. Better not.',
  'comer_beber:caneca': 'You drink the leftover coffee in the mug. It was cold. And from 2019. Instant regret.',
  'violencia:frascos': 'You think about smashing the vials. They bubble harder, as if to say "try it." You do not.',
  'violencia:planta': 'You threaten Dona Gertrudes. She opens her mouth, shows 40 teeth, and you reconsider your choices.',
  'comer_beber:planta': 'You try to bite the carnivorous plant. It tries to bite you first. It is faster.',
  'nada_disso:planta': 'Dona Gertrudes watches you hungrily. Better keep your distance.',
};

const SABOR = {
  educado: ['(You are so polite that even the door is embarrassed.)', '(The narrator appreciates your kindness.)'],
  rude: ['(The narrator noted your rudeness. It does not forget.)', '(Easy. The objects are not to blame.)'],
  engracado: ['(The narrator laughed on the inside.)', '(Nice! Too bad the door has no sense of humor.)'],
};
const SABOR_BIP = {
  educado: ['Such good manners! Bip approves.', 'Bip likes this human.'],
  rude: ['Watch your language, human.', 'Bip heard that. 😒'],
  engracado: ['HA-HA-BEEP.', 'Joke detected. Laughing in binary: 01101000 01100001.'],
};

// ------------------------------------------------------------------ hints
function objetivo(g) {
  const f = g.f, L = g.locais;
  if (f.escapou) return null;
  if (g.sala === 'saida') return 'teclado';
  if (g.sala === 'escritorio') {
    if (!f.gavetaAberta && L.chavinha === 'gaveta') return 'gaveta';
    if (L.chavinha === 'gaveta') return 'chavinha';
    if (!f.cofreAberto) return !f.quadroLido ? 'quadro' : !f.relogioVisto ? 'relogio' : 'cofre';
    if (L.cartao === 'cofre') return 'cartao';
    if (!f.portaLabAberta) return 'porta_lab';
    return f.terminalLiberado ? 'ir_saida_longe' : 'ir_lab';
  }
  if (!f.chipInstalado) {
    if (!f.caixinhaAberta) return L.chavinha !== 'inv' ? 'buscar_chavinha' : (g.bip.conversas === 0 && !f.estanteVista ? 'bip' : 'caixinha');
    if (L.chip === 'caixinha') return 'chip';
    return 'dar_chip';
  }
  if (g.bip.emburrado && !f.senhaRevelada) return 'desculpas';
  if (!f.terminalLiberado) return 'terminal';
  return 'ir_saida';
}
const DICAS = {
  gaveta: ['There is a **drawer** in the desk. Drawers are made to be opened.', 'Open the desk drawer: "open the drawer".'],
  chavinha: ['Something golden is shining inside the drawer.', 'Pick up the tiny key: "pick up the key".'],
  quadro: ['There is more than scribbles on the **whiteboard**.', 'Read the whiteboard: "read the whiteboard".'],
  relogio: ['The board mentions the time when time stopped. There is a **stopped clock** on the wall…', 'Look at the clock: "what time does it show?".'],
  cofre: ['Stopped clock + whiteboard formula = the **safe** code.', 'The clock stopped at 3:14. Enter this on the safe: "enter 314 on the safe".'],
  cartao: ['Whatever is inside the safe opens something.', 'Pick up the access card: "pick up the card".'],
  porta_lab: ['The card reader on the **metal door** looks hungry.', 'Swipe the card at the door: "use the card on the door".'],
  ir_lab: ['The **laboratory** is waiting on the other side of the metal door.', 'Go in: "go to the laboratory".'],
  ir_saida_longe: ['The exit door is in the laboratory.', '"go to the laboratory" and then "go to the exit".'],
  bip: ['Robot **Bip** knows more than it seems. Talk to it.', 'Speak to it: "Bip, can you help me?".'],
  buscar_chavinha: ['The box on the bookcase has a tiny golden lock… and you left something golden in the **office**.', 'Return to the office and pick up the tiny key from the desk drawer.'],
  caixinha: ['There is a small box with a tiny golden lock on the **bookcase**. You are carrying something tiny and golden.', 'Use the key: "open the box with the key".'],
  chip: ['There is a **chip** waiting in the box.', 'Pick up the chip: "pick up the chip".'],
  dar_chip: ['Bip has an **empty compartment** in its chest, the size of a chip…', 'Fit the chip into Bip: "put the chip in Bip".'],
  desculpas: ['Bip is sulking and will not tell you anything like this.', 'Apologize: "sorry, Bip".'],
  terminal: ['The **terminal** password is the name of a cat. There is a portrait of it in the office, and Bip knows it too.', 'Enter this on the terminal: "enter pipoca on the terminal".'],
  ir_saida: ['The **exit door** is unlocked. What are you waiting for?', 'Go to the exit: "go to the exit".'],
  teclado: ['The door code was on the **terminal** screen.', 'Enter the keypad code: "enter 427 on the keypad".'],
};
function darDica(g) {
  const o = objetivo(g);
  if (!o) return 'You already escaped! You do not need a hint.';
  const n = (g.dicasPorObjetivo[o] = (g.dicasPorObjetivo[o] || 0) + 1);
  g.n.dicas++;
  return DICAS[o][Math.min(n - 1, 1)];
}

// ------------------------------------------------------------------ clickable examples (change with the game state)
const EX_OBJ = {
  gaveta: ['look at the desk', 'pull open the drawer'],
  chavinha: ['pick up the tiny key', 'put the key in your pocket 🔑'],
  quadro: ['what is written on the board?', 'read the whiteboard'],
  relogio: ['what time does this clock show?'],
  cofre: ['try opening the safe'],
  cartao: ['pick up the access card 💳'],
  porta_lab: ['swipe the card at the door'],
  ir_lab: ['let us go to the laboratory'],
  ir_saida_longe: ['go back to the laboratory'],
  bip: ['Bip, please help me', 'hey robot, how is it going?'],
  buscar_chavinha: ['go back to the office'],
  caixinha: ['look at the bookcase', 'open the box with the tiny key'],
  chip: ['pick up the chip'],
  dar_chip: ['put the chip in Bip'],
  desculpas: ['sorry, Bip 🙏'],
  terminal: ['turn on the computer'],
  ir_saida: ['let us go to the exit!'],
  teclado: ['enter 4-2-7 on the keypad'],
};
const EX_FUN = {
  escritorio: ['kick the safe 🦶', 'eat the mug', 'help me, I am lost', 'what is the capital of France?', 'asdfgh', 'open the door please'],
  laboratorio: ['Bip, hurry up, you old tin can!', 'drink the green liquid', 'teleport me out of here', 'do a little dance 💃'],
  saida: ['pet the plant', 'lift the doormat', 'shout for help!!!'],
};
function exemplos(g) {
  const o = objetivo(g);
  if (!o) return [];
  let prog = [...(EX_OBJ[o] || [])];
  if (o === 'cofre' && g.f.quadroLido && g.f.relogioVisto) prog = ['enter 3-1-4 on the safe', ...prog];
  if (o === 'terminal' && g.f.senhaRevelada) prog = ['enter pipoca on the terminal'];
  let fun = EX_FUN[g.sala].filter((t) => !(g.bip.emburrado && t.includes('old tin can')));
  const k = g.n.comandos % fun.length;
  fun = [...fun.slice(k), ...fun.slice(0, k)].slice(0, 6 - Math.min(3, prog.length));
  return [...prog.slice(0, 3), ...fun];
}

// ------------------------------------------------------------------ execute an action
// ctx = { text, tone, toneProbability, absurdity, object, clicked }
export function executar(g, id, ctx) {
  const f = g.f, L = g.locais;
  const saida = [];
  const N = (texto) => saida.push({ tipo: 'narrador', texto });
  const B = (texto) => saida.push({ tipo: 'bip', texto });
  const S = (texto) => saida.push({ tipo: 'sucesso', texto });
  let alvo = acoesValidas(g).find((a) => a.id === id)?.alvo || null;
  let efeito = 'pulse';
  const tom = ctx.tomP >= 0.5 ? ctx.tom : 'neutro'; // i18n-exempt: existing tone enum value

  switch (id) {
    // ---------------- office
    case 'examinar_mesa':
      N(f.mesaVista ? 'The desk is still a mess. Geniuses do not tidy desks.' + (f.gavetaAberta ? ' The drawer is open.' : ' The **drawer** is still closed.')
        : 'Papers covered in calculations, a **mug** that says "WORLD\'S BEST SCIENTIST (according to me)" and a slightly stuck **drawer**.');
      f.mesaVista = true; break;
    case 'abrir_gaveta':
      f.gavetaAberta = true; efeito = 'open';
      N('You pull the drawer. It creaks, resists, then gives way. Inside: a **tiny golden key**, three paper clips, and a piece of gum from 2019.'); break;
    case 'olhar_gaveta':
      N(L.chavinha === 'gaveta' ? 'Three paper clips, a piece of gum from 2019, and the **tiny golden key** glinting.' : 'Just three paper clips and a piece of gum from 2019. You think about the gum. No.'); break;
    case 'pegar_chavinha':
      darItem(g, 'chavinha'); efeito = 'take';
      S('You picked up the **tiny golden key**. Small, shiny, and engraved with a **π**. It must fit some very tiny lock.'); break;
    case 'examinar_caneca':
      N('The mug says "WORLD\'S BEST SCIENTIST (according to me)". There is some coffee left from yesterday. Or 2019. Hard to tell.'); break;
    case 'ler_quadro':
      f.quadroLido = true;
      N('Among doodles of rockets and a cat, someone wrote in red: **"SAFE = the exact time when time stopped"**. Underneath, in smaller letters: "if you forget, look at the wall, Maestro".'); break;
    case 'examinar_retrato':
      f.retratoVisto = true;
      N('An oil portrait of an orange cat with a smug expression. The nameplate reads: **"Pipoca — the real boss of this laboratory"**.'); break;
    case 'examinar_relogio':
      f.relogioVisto = true;
      N('The wall clock stopped at **3:14**. Its hands are perfectly still. Dr. Maestro is such a nerd that even the clock stopped at π.'); break;
    case 'usar_cofre': {
      const cod = temPi(ctx.texto) ? '314' : digitos(ctx.texto);
      if (!cod) { N('A steel safe with a **3-digit** keypad. No keyhole, just a code. Try something like "enter 123 on the safe".'); break; }
      g.codigos.cofre = cod.slice(0, 3);
      if (cod.length !== 3) { N(`The safe keypad accepts exactly **3 digits**. You entered ${cod.length}.`); efeito = 'shake'; break; }
      if (cod === '314') {
        f.cofreAberto = true; efeito = 'open';
        S((temPi(ctx.texto) ? 'You enter **π**. The safe, also a nerd, approves. ' : 'You enter **3-1-4**. ') + '*Click. Click. CLUNK.* The safe door slowly swings open with a dramatic puff of smoke. Inside: an **access card**.');
        break;
      }
      g.n.errosCofre++; efeito = 'shake';
      N(`You enter **${cod}**. *BUZZ.* Red light. The safe remains closed and somehow seems to be mocking you.` + (g.n.errosCofre >= 2 ? ' (The whiteboard mentions a clock…)' : ''));
      break;
    }
    case 'olhar_cofre':
      N(L.cartao === 'cofre' ? "Inside the safe: Dr. Maestro's **access card**." : 'The safe is empty. Only the echo of a "but how?!" remains.'); break;
    case 'pegar_cartao':
      darItem(g, 'cartao'); efeito = 'take';
      S("You picked up the **access card**. In the photo, Dr. Maestro is winking. He's winking in every photo."); break;
    case 'usar_porta_lab':
      if (!tem(g, 'cartao')) { efeito = 'shake'; N('The metal door is locked. The card reader flashes **red**, bored.'); break; }
      f.portaLabAberta = true; efeito = 'open';
      S('You swipe the card. *BEEP-BEEP!* **Green** light. The door slides open with a science-fiction movie hiss.');
      irPara(g, 'laboratorio');
      N(descreverSala(g));
      B('BEEP-BOOP! Human detected. Bip does not remember who you are. Bip does not remember who Bip is.');
      alvo = 'bip';
      break;
    case 'ir_laboratorio':
      irPara(g, 'laboratorio'); N('You return to the laboratory. ' + descreverSala(g)); alvo = 'bip'; break;

    // ---------------- laboratory
    case 'falar_com_bip': {
      g.bip.conversas++;
      if (g.bip.emburrado) { B(BIP_EMBURRADO[tom] || BIP_EMBURRADO.neutro); if (tom === 'rude') ajustaHumor(g, -10); break; }
      if (tom === 'rude') { g.bip.emburrado = true; g.bip.ultimoTom = 'rude'; ajustaHumor(g, -25); efeito = 'shake'; B(pick(g, 'bipOfendido', BIP_OFENDIDO)); break; }
      g.bip.ultimoTom = tom; ajustaHumor(g, tom === 'educado' ? 15 : tom === 'engracado' ? 10 : 0);
      const est = estagioBip(g);
      B(FALAS_BIP[est][tom] || FALAS_BIP[est].neutro);
      if (est === 'C') f.senhaRevelada = true;
      break;
    }
    case 'pedir_desculpas_bip':
      g.bip.emburrado = false; g.bip.ultimoTom = 'educado'; ajustaHumor(g, 20);
      B('*Bip slowly turns around.* Apology accepted. Bip is an advanced robot.' + (f.chipInstalado && !f.terminalLiberado ? ' And since you asked so nicely: the terminal password is **pipoca**.' : ''));
      if (f.chipInstalado) f.senhaRevelada = true;
      break;
    case 'examinar_bip':
      N(f.chipInstalado ? 'Bip is about the size of a medium dog, with a screen for a face and little wheels. The **memory chip** in its chest glows blue and happy.'
        : 'Bip is about the size of a medium dog, with a screen for a face and little wheels. There is an **empty compartment** the size of a chip in its chest.');
      if (g.bip.emburrado) N('It has its back to you. You can hear a quiet *hmph*.');
      break;
    case 'dar_chip_bip':
      usarItem(g, 'chip'); f.chipInstalado = true; efeito = 'open';
      if (g.bip.emburrado) {
        N('You fit the chip into Bip\'s chest. It shakes, blinks, and makes a noise like a modem from 1998.');
        B('**MEMORY RESTORED.** Bip remembered everything, including how rude you were. No apology, no password. 😤');
      } else {
        N('You fit the chip into Bip\'s chest. It shakes, blinks, and makes a noise like a modem from 1998…');
        B('**MEMORY RESTORED!** Bip remembered everything! The terminal password is **pipoca**, the Doctor\'s cat\'s name. He uses that password for EVERYTHING.');
        f.senhaRevelada = true; g.bip.ultimoTom = 'educado'; ajustaHumor(g, 15);
      }
      break;
    case 'examinar_estante':
      f.estanteVista = true;
      N('Books such as "Quantum Physics for Cats", "How to Escape from Laboratories — vol. 2", and "Bread: A Passion". On one shelf sits a **small metal box** with a tiny golden lock.'
        + (f.caixinhaAberta ? (L.chip === 'caixinha' ? ' The box is open, with a **chip** inside.' : ' The box is open and empty.') : ''));
      break;
    case 'abrir_caixinha':
      f.estanteVista = true;
      if (!tem(g, 'chavinha')) { efeito = 'shake'; N('Locked. The lock is tiny and golden, just the size of a tiny key. A tiny golden key, perhaps.' + (L.chavinha === 'gaveta' ? ' (You saw something like that in the office…)' : '')); break; }
      usarItem(g, 'chavinha'); f.caixinhaAberta = true; efeito = 'open';
      S('The tiny golden key fits perfectly. *Click.* Inside the box, on a little velvet pillow, sits a **memory chip** labeled "BIP MEMORY — DO NOT LOSE (again)." The tiny key gets stuck in the lock.');
      break;
    case 'olhar_caixinha':
      N(L.chip === 'caixinha' ? 'The **memory chip** is in the box, on a little velvet pillow.' : 'The box is empty. The little velvet pillow looks sad.'); break;
    case 'pegar_chip':
      darItem(g, 'chip'); efeito = 'take';
      S('You picked up the **memory chip**. Bip looks at the chip. The chip looks at Bip. A moving moment.'); break;
    case 'usar_terminal': {
      const t = tentativaSenha(ctx.texto);
      if (!t) {
        N('The screen flashes: **PASSWORD: ______** (6 letters). In tiny print underneath: ' + (f.chipInstalado ? '"Hint: ask Bip."' : '"Hint: ask Bip. Oh, right: Bip has no memory."') + ' To try one, enter something like "type banana on the terminal".');
        break;
      }
      if (!t.ok) { g.n.errosSenha++; efeito = 'shake'; N(`You enter **${t.palavra}**. *BZZZT.* INCORRECT PASSWORD. The terminal displays an ASCII cat laughing: (=^･ω･^=)`); break; }
      f.terminalLiberado = true; f.portaSaidaAberta = true; f.senhaRevelada = true; efeito = 'open';
      S('You enter **pipoca**. *TADAAA!* **ACCESS GRANTED.** The screen reads: "• Buy food for Pipoca • Fix Bip • Exit door code: **4-2-7** (DO NOT FORGET AGAIN)." A heavy *clunk* echoes: the **exit door** unlocks!');
      break;
    }
    case 'ler_terminal':
      N('The terminal screen reads: "• Buy food for Pipoca • Fix Bip • Exit door code: **4-2-7** (DO NOT FORGET AGAIN)."'); break;
    case 'examinar_frascos':
      N('Vials bubble in green, purple, and a color you have never seen. One is labeled **"DO NOT DRINK (seriously, Maestro)"**.'); break;
    case 'usar_porta_saida':
      efeito = 'shake'; N('The reinforced door is locked. A thick cable connects the lock to the **terminal**. No password, no way out.'); break;
    case 'ir_saida':
      irPara(g, 'saida'); efeito = 'open';
      N('You pass through the reinforced door. ' + descreverSala(g)); alvo = 'teclado'; break;
    case 'voltar_escritorio':
      irPara(g, 'escritorio'); N('You return to the office. Nothing has changed. The coffee is still cold.'); alvo = null; break;

    // ---------------- exit
    case 'usar_teclado_saida': {
      const cod = digitos(ctx.texto);
      if (!cod) { N('A **3-digit** keypad. Someone scribbled on it: "the code is on the terminal, genius".'); break; }
      g.codigos.saida = cod.slice(0, 3);
      if (cod.length !== 3) { efeito = 'shake'; N(`The keypad accepts exactly **3 digits**. You entered ${cod.length}.`); break; }
      if (cod !== '427') { g.n.errosSaida++; efeito = 'shake'; N(`You enter **${cod}**. *FOOOOM!* A game-show buzzer. Wrong.` + (g.n.errosSaida >= 2 ? ' (The code was on the terminal screen…)' : '')); break; }
      f.escapou = true; g.fim = Date.now(); efeito = 'escape'; alvo = 'teclado';
      S('You enter **4-2-7**. *Click… CLUNK… CREEEEAK.* The door opens and sunlight floods the hallway. Outside, Dr. Maestro stands holding a bag of bread, stunned: "But… how?!" You take a cheese bread roll from his bag and walk away. **YOU ESCAPED!** 🎉');
      break;
    }
    case 'examinar_planta':
      N('A carnivorous plant named (according to its little sign) **Dona Gertrudes**. It looks hungry. You decide not to pet it.'); break;
    case 'examinar_capacho':
      N('The doormat says **"COME BACK SOON"**. Underneath it: nothing. Who hides a key under a doormat in 2026?'); break;
    case 'voltar_laboratorio':
      irPara(g, 'laboratorio'); N('You return to the laboratory. ' + (g.bip.emburrado ? 'Bip pretends not to see you.' : 'Bip waves both little hands.')); alvo = 'bip'; break;

    // ---------------- generic actions
    case 'olhar_ao_redor': N(descreverSala(g)); alvo = null; break;
    case 'ver_inventario':
      alvo = null;
      N(g.inv.length ? 'You are carrying: ' + g.inv.map((i) => `${ITENS[i].emoji} **${ITENS[i].nome}**`).join(', ') + '.' : 'Your pockets are empty. Not even a piece of gum.'); break;
    case 'examinar_item': {
      alvo = null;
      const it = g.inv.includes(ctx.objeto) ? ctx.objeto : g.inv.length === 1 ? g.inv[0] : null;
      if (it) N(`${ITENS[it].emoji} **${ITENS[it].curto}.** ${ITENS[it].desc}`);
      else N(g.inv.length ? 'You are carrying: ' + g.inv.map((i) => `${ITENS[i].emoji} **${ITENS[i].nome}**`).join(', ') + '.' : 'Your pockets are empty.');
      break;
    }
    case 'pedir_dica':
      alvo = null; saida.push({ tipo: 'dica', texto: darDica(g) }); break;
    default: { // acao_impossivel
      g.n.impossiveis++;
      const cat = ABSURDO[ctx.absurdo] ? ctx.absurdo : 'nada_disso';
      const obj = OBJ[ctx.objeto] && objetosReferencia(g).includes(ctx.objeto) ? ctx.objeto : null;
      alvo = obj; efeito = cat === 'violencia' ? 'shake' : 'pulse';
      if (obj === 'bip' && (cat === 'violencia' || tom === 'rude') && g.sala === 'laboratorio') {
        g.bip.emburrado = true; g.bip.ultimoTom = 'rude'; ajustaHumor(g, -25); efeito = 'shake';
        N('You charge at Bip. It dodges with a grace you would not expect from a robot on wheels.');
        B('Assault recorded in 4K. Bip is **sulking**. 😤');
        break;
      }
      const esp = obj && IMPOSSIVEL_ESPECIAL[`${cat}:${obj}`];
      if (esp) { N(esp); break; }
      const banco = IMPOSSIVEL[cat];
      if (obj && banco.obj && !OBJ[obj].pl) N(preencher(pick(g, 'imp:' + cat + ':obj', banco.obj), obj));
      else N(pick(g, 'imp:' + cat, banco.solo || IMPOSSIVEL.nada_disso.solo));
    }
  }

// Small reactions to TONE (the other half of Jev's decision): Bip in the laboratory, narrator elsewhere.
  const tomForte = ctx.tomP >= 0.75 && ctx.tom !== 'neutro'; // i18n-exempt: existing tone enum value
  const acaoDoBip = ['falar_com_bip', 'pedir_desculpas_bip', 'dar_chip_bip'].includes(id);
  if (tomForte && !acaoDoBip && id !== 'acao_impossivel' && !f.escapou && g.n.comandos - g.sabor >= 3) {
    g.sabor = g.n.comandos;
    if (g.sala === 'laboratorio' && !g.bip.emburrado) {
      B(pick(g, 'saborBip:' + ctx.tom, SABOR_BIP[ctx.tom]));
      g.bip.ultimoTom = ctx.tom; ajustaHumor(g, ctx.tom === 'rude' ? -10 : 5);
    } else {
      saida.push({ tipo: 'sabor', texto: pick(g, 'sabor:' + ctx.tom, SABOR[ctx.tom]) });
    }
  }
  return { saida, alvo, efeito };
}

// ------------------------------------------------------------------ end of game
const TITULOS = {
  educado: '🎩 Laboratory Diplomat',
  engracado: '🤡 Comedian on Duty',
  rude: '😤 Rude, but Efficient',
  neutro: '🤖 Almost a Robot',
};
export function resumoFim(g) {
  const tons = g.tons;
  const semNeutro = Object.entries(tons).filter(([k]) => k !== 'neutro').sort((a, b) => b[1] - a[1]); // i18n-exempt: existing tone enum value
  const dom = semNeutro[0] && semNeutro[0][1] >= 2 ? semNeutro[0][0] : 'neutro'; // i18n-exempt: existing tone enum value
  const lat = g.lat.length ? Math.round(g.lat.reduce((a, b) => a + b, 0) / g.lat.length) : null;
  return {
    tempo_ms: (g.fim || Date.now()) - g.inicio,
    comandos: g.n.comandos,
    dicas: g.n.dicas,
    precisao: g.n.comandos ? (g.n.comandos - g.n.duvidas) / g.n.comandos : 1,
    titulo: TITULOS[dom],
    tons,
    lat_media: lat,
    custo: g.custo,
    decisoes: g.lat.length,
    ranqueado: g.ranqueado,
  };
}

// ------------------------------------------------------------------ public view (what the browser receives)
export function publico(g) {
  return {
    sala: g.sala,
    salaNome: SALAS[g.sala].titulo,
    salaN: SALAS[g.sala].n,
    flags: { ...g.f, chavinhaNaGaveta: g.locais.chavinha === 'gaveta', cartaoNoCofre: g.locais.cartao === 'cofre', chipNaCaixinha: g.locais.chip === 'caixinha' },
    inventario: g.inv.map((id) => ({ id, nome: ITENS[id].curto, emoji: ITENS[id].emoji })),
    bip: { humor: g.bip.humor, emburrado: g.bip.emburrado, rosto: rostoBip(g) },
    visitadas: g.visitadas,
    stats: { comandos: g.n.comandos, dicas: g.n.dicas, inicio: g.inicio, fim: g.fim, agora: Date.now() },
    exemplos: exemplos(g),
    acoes: acoesValidas(g).map((a) => a.id),
    codigos: g.codigos,
    duvida: g.duvida ? g.duvida.opcoes.map((id) => ({ id, rotulo: g.duvida.rotulos[id] })) : null,
    fim: g.f.escapou ? resumoFim(g) : null,
  };
}
