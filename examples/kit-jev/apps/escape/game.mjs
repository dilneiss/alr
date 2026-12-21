// Escape Room engine: "Dr. Maestro's Laboratory".
// Golden rule: Jev CHOOSES one currently valid action from the dynamic list built here.
// Every line the player reads is written in this file; the model never invents story text.

export const CONFIDENCE_THRESHOLD = 0.55;
const MAX_TURNS = 30; // memory: about 30 KB per game at most

export const ROOMS = {
  office: { name: "Dr. Maestro's Office", title: "Dr. Maestro's Office", n: 1 },
  laboratory: { name: 'Laboratory', title: 'Laboratory', n: 2 },
  exit: { name: 'Exit', title: 'Exit Hallway', n: 3 },
};

export const ITEMS = {
  key: { name: 'tiny golden key', short: 'Tiny Golden Key', emoji: '🔑', description: 'Small and golden, with a **π** engraved on it. It opens an extremely tiny lock.' },
  card: { name: 'access card', short: 'Access Card', emoji: '💳', description: "Dr. Maestro's card. In the photo, he's winking. He's winking in every photo." },
  chip: { name: 'memory chip', short: 'Memory Chip', emoji: '💾', description: 'Label: **"BIP MEMORY — DO NOT LOSE (again)"**.' },
};

// Objects the player may mention (for the "object" question and humorous responses).
const OBJ = {
  desk: { name: 'desk', description: 'The office desk' },
  drawer: { name: 'drawer', description: 'The desk drawer' },
  mug: { name: 'mug', description: 'The coffee mug on the desk' },
  whiteboard: { name: 'whiteboard', description: 'The whiteboard with the formula' },
  portrait: { name: 'cat portrait', description: 'The cat portrait on the wall' },
  clock: { name: 'clock', description: 'The stopped wall clock' },
  safe: { name: 'safe', description: 'The wall safe' },
  lab_door: { name: 'metal door', description: 'The office metal door leading to the laboratory' },
  bip: { name: 'Bip', description: 'The robot Bip' },
  bookcase: { name: 'bookcase', description: 'The bookcase' },
  box: { name: 'small box', description: 'The metal box on the bookcase' },
  terminal: { name: 'terminal', description: 'The terminal (computer)' },
  vials: { name: 'bubbling vials', pl: true, description: 'The bubbling vials' },
  exit_door: { name: 'exit door', description: 'The reinforced door leading to the exit' },
  keypad: { name: 'door keypad', description: 'The numeric keypad on the exit door' },
  plant: { name: 'carnivorous plant', description: 'The potted carnivorous plant' },
  doormat: { name: 'doormat', description: 'The doormat on the floor' },
  key: { name: 'tiny key', description: 'The tiny golden key' },
  card: { name: 'access card', description: 'The access card' },
  chip: { name: 'memory chip', description: 'The memory chip' },
};
const OBJECTS_BY_ROOM = {
  office: ['desk', 'drawer', 'mug', 'whiteboard', 'portrait', 'clock', 'safe', 'lab_door'],
  laboratory: ['bip', 'bookcase', 'box', 'terminal', 'vials', 'exit_door'],
  exit: ['keypad', 'plant', 'doormat'],
};

export const TONE = {
  polite: 'Polite: says please or thank you, greets, or speaks kindly',
  neutral: 'Neutral: a direct command with no special emotion',
  rude: 'Rude: insults, offense, or aggressive impatience',
  funny: 'Funny: a joke, pun, teasing, laughter, or playful remark',
};

export const ABSURD = {
  violence: 'Violence or destruction: breaking, kicking, punching, exploding, forcing a lock, attacking',
  magic: 'Magic or superpowers: flying, teleporting, walking through walls, casting spells',
  eat_drink: 'Eating, drinking, licking, or tasting something',
  off_topic: 'Off-topic: real-world questions, random chat, or requests unrelated to the room',
  cheating: 'Cheating: asking directly for an answer, code, or solution, skipping a level, or hacking the game',
  party: 'Singing, dancing, shouting, partying, or making a mess',
  give_up: 'Giving up, crying, sleeping, complaining, or wanting to stop playing',
  nonsense: 'Nonsense, random letters, only emoji, or something incomprehensible',
  not_applicable: 'Not applicable: the command is a normal action in the game',
};

// ------------------------------------------------------------------ utilities
function art(id) {
  const o = OBJ[id];
  return { o: `the ${o.name}`, O: `The ${o.name}`, do: `of the ${o.name}`, no: `in the ${o.name}`, a: 'a' };
}
const fillTemplate = (tpl, id) => tpl.replace(/\{(o|O|do|no|a)\}/g, (_, k) => art(id)[k]);
export const normalize = (s) => String(s || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
const stripMarkup = (s) => s.replace(/\*\*/g, '');

function pick(g, chave, list) {
  if (g.rotation[chave] == null) g.rotation[chave] = Math.floor(Math.random() * list.length);
  const v = list[g.rotation[chave] % list.length];
  g.rotation[chave]++;
  return v;
}

const NUM = { zero: 0, um: 1, uma: 1, dois: 2, duas: 2, tres: 3, quatro: 4, cinco: 5, seis: 6, sete: 7, oito: 8, nove: 9, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9 }; // i18n-exempt: Portuguese number words accepted in player commands.
// Extract a numeric code from text (Jev chooses the action; a shared parser reads the digits).
export function digits(text) {
  const t = normalize(text);
  const d = (t.match(/\d/g) || []).join('');
  if (d) return d;
  const palavras = t.split(/[^a-z]+/).filter((w) => w in NUM);
  return palavras.length >= 3 ? palavras.map((w) => NUM[w]).join('') : '';
}
const hasPi = (text) => /π/.test(text) || /(^|[^a-z])pi([^a-z]|$)/.test(normalize(text));

const STOP_WORDS = new Set('digita digitar digite digito escreve escrever escreva coloca colocar coloque poe por bota botar tenta tentar tente testa testar usa usar use insere inserir insira manda mandar senha a o e no na do da de em pra para com terminal computador pc tela teclado ai ali isso essa esse ele ela type password the in on enter entra entrar login acessar acessa liga ligar qual que eh por favor bip agora logo vai vamos bora uma um nele nela dele dela sistema'.split(' ')); // i18n-exempt: Portuguese stop words used to recognize player commands.
// Terminal password attempt: null = not attempted (only inspected); { ok } = correct; { word } = incorrect.
export function passwordAttempt(text) {
  const t = normalize(text);
  if (/\bpipoca\b/.test(t) || t.includes('pipoca')) return { ok: true };
  const aspas = String(text).match(/["“”'‘’]([^"“”'‘’]{1,24})["“”'‘’]/);
  if (aspas) return { ok: false, palavra: aspas[1].trim().slice(0, 20) };
  const sinal = /(digit|escrev|coloc|tent|test|insir|inser|senha|password|enter|type|bota|poe|entra com)/.test(t); // i18n-exempt: bilingual command-recognition keywords
  const palavras = t.replace(/[^a-z0-9\s]/g, ' ').split(/\s+/).filter(Boolean);
  const uteis = palavras.filter((w) => !STOP_WORDS.has(w));
  if (!uteis.length) return null;
  if (!sinal && palavras.length > 1) return null;
  return { ok: false, palavra: uteis[0].slice(0, 20) };
}

// ------------------------------------------------------------------ state
export function newGame() {
  const g = {
    room: 'office',
    flags: {
      deskSeen: false, drawerOpen: false, whiteboardRead: false, clockSeen: false, portraitSeen: false, safeOpen: false,
      labDoorOpen: false, bookcaseSeen: false, boxOpen: false, chipInstalled: false, passwordRevealed: false,
      terminalUnlocked: false, exitDoorOpen: false, escaped: false,
    },
    locations: { key: 'drawer', card: 'safe', chip: 'box' }, // inventory locations start in their containers
    inventory: [],
    bip: { mood: 50, sulking: false, conversations: 0, lastTone: null },
    visited: ['office'],
    hintsByGoal: {},
    stats: { commands: 0, hints: 0, questions: 0, impossible: 0, safeErrors: 0, passwordErrors: 0, exitErrors: 0 },
    tones: { polite: 0, neutral: 0, rude: 0, funny: 0 },
    rotation: {}, flavor: -10, history: [], latencies: [], cost: 0, codes: { safe: '', exit: '' },
    startedAt: Date.now(), endedAt: null, turns: [], pendingChoice: null, ranked: false,
  };
  recordTurn(g, {
    lines: [
      { type: 'narrator', text: 'You wake up in a swivel chair. Stuck to your forehead is a note: **"Went to buy bread. Do NOT touch ANYTHING. — Dr. Maestro"**. The door is locked. Time to touch everything.' },
      { type: 'narrator', text: describeRoom(g) },
    ],
  });
  return g;
}

export function recordTurn(g, turn) {
  g.turns.push(turn);
  if (g.turns.length > MAX_TURNS) g.turns.splice(0, g.turns.length - MAX_TURNS);
}

const hasItem = (g, item) => g.inventory.includes(item);
function giveItem(g, item) { if (!g.inventory.includes(item)) g.inventory.push(item); g.locations[item] = 'inventory'; }
function consumeItem(g, item) { g.inventory = g.inventory.filter((i) => i !== item); g.locations[item] = 'used'; }
function goTo(g, room) { g.room = room; if (!g.visited.includes(room)) g.visited.push(room); }

// ------------------------------------------------------------------ valid actions (the list sent to Jev)
export function validActions(g) {
  const A = [];
  const add = (id, description, label, target) => A.push({ id, description, label, target });
  const f = g.flags, L = g.locations;
  if (g.room === 'office') {
    add('examine_desk', 'Look at, examine, or investigate the desk and what is on it (papers, mug)', 'look at the desk', 'desk');
    if (!f.drawerOpen) add('open_drawer', 'Open, pull, force, or unlock the desk drawer', 'open the drawer', 'drawer');
    else add('look_in_drawer', 'Look inside or rummage through the open desk drawer', 'look inside the drawer', 'drawer');
    if (f.drawerOpen && L.key === 'drawer') add('pick_up_key', 'Pick up or pocket the tiny golden key inside the drawer', 'pick up the tiny key', 'drawer');
    add('examine_mug', 'Look at, pick up, or move the coffee mug on the desk', 'look at the mug', 'mug');
    add('read_whiteboard', 'Read, look at, or examine the whiteboard and the formula written on it', 'read the whiteboard', 'whiteboard');
    add('examine_portrait', 'Look at the cat portrait (painting or photo) hanging on the wall', 'look at the cat portrait', 'portrait');
    add('examine_clock', 'Look at the stopped wall clock, check its time, or move its hands', 'look at the clock', 'clock');
    if (!f.safeOpen) add('use_safe', 'Examine or try to open the wall safe, or enter a numeric code on its keypad (even if the command is just a number)', 'try to open the safe', 'safe');
    else add('look_in_safe', 'Look inside the open safe', 'look inside the safe', 'safe');
    if (f.safeOpen && L.card === 'safe') add('pick_up_card', 'Pick up or pocket the access card inside the safe', 'pick up the access card', 'safe');
    if (!f.labDoorOpen) add('use_lab_door', 'Open, unlock, or pass through the metal door to the laboratory, including swiping a card at its reader', 'open the metal door', 'lab_door');
    else add('go_to_laboratory', 'Go through the open metal door to the laboratory: enter, move forward, or continue', 'go to the laboratory', 'lab_door');
  } else if (g.room === 'laboratory') {
    add('talk_to_bip', 'Talk to robot Bip: call to it, greet it, insult it, ask for help, ask a question, or chat', 'talk to Bip', 'bip');
    if (g.bip.sulking) add('apologize_to_bip', 'Apologize to Bip, make up, or compliment it so it stops being angry', 'apologize to Bip', 'bip');
    add('examine_bip', 'Look at or examine robot Bip: its appearance, body, and chest compartment', 'examine Bip', 'bip');
    if (hasItem(g, 'chip')) add('give_chip_to_bip', 'Place, fit, install, or hand the memory chip to robot Bip', 'install the chip in Bip', 'bip');
    add('examine_bookcase', 'Look at the bookcase and what is on its shelves', 'look at the bookcase', 'bookcase');
    if (!f.boxOpen) add('open_box', 'Open the locked metal box on the bookcase, including using a key in its lock', 'open the small box', 'box');
    else add('look_in_box', 'Look inside the open box on the bookcase', 'look inside the small box', 'box');
    if (f.boxOpen && L.chip === 'box') add('pick_up_chip', 'Pick up or pocket the memory chip inside the box', 'pick up the chip', 'box');
    if (!f.terminalUnlocked) add('use_terminal', 'Use the terminal (computer): look at the screen, turn it on, log in, or enter a password, even if the command is just a word that might be the password', 'use the terminal', 'terminal');
    else add('read_terminal', 'Read the unlocked terminal screen', 'read the terminal', 'terminal');
    add('examine_vials', 'Look at or examine the bubbling vials on the workbench', 'look at the vials', 'vials');
    if (!f.exitDoorOpen) add('use_exit_door', 'Open or pass through the reinforced door leading to the exit hallway', 'open the exit door', 'exit_door');
    else add('go_exit', 'Go through the unlocked reinforced door to the exit hallway: move forward, flee, or continue', 'go to the exit', 'exit_door');
    add('go_back_to_office', 'Return to the office', 'return to the office', null);
  } else {
    add('use_exit_keypad', 'Enter a code on the exit door keypad (even if the command is just a number), or try to open the exit door', 'enter the exit code', 'keypad');
    add('examine_plant', 'Look at, touch, or move the potted carnivorous plant', 'look at the plant', 'plant');
    add('examine_doormat', 'Look at or lift the doormat', 'look at the doormat', 'doormat');
    add('go_back_to_laboratory', 'Return to the laboratory', 'return to the laboratory', null);
  }
  add('look_around', 'Look around, describe the place, ask where you are, or ask what is nearby', 'look around', null);
  if (g.inventory.length) add('examine_item', 'Closely examine an item the player is carrying (' + g.inventory.map((i) => ITEMS[i].name).join(', ') + ')', 'examine an item', null);
  add('check_inventory', 'See what the player is carrying (inventory, pockets, backpack)', 'check inventory', null);
  add('ask_for_hint', 'Ask for help or a hint, or say you are lost or stuck', 'ask for a hint', null);
  add('impossible_action', 'None of the actions above: a command unrelated to this scene, nonsensical, impossible, violent, or not allowed in the game', 'impossible action', null);
  return A;
}

function referenceObjects(g) {
  const ids = [...OBJECTS_BY_ROOM[g.room]];
  for (const i of g.inventory) if (!ids.includes(i)) ids.push(i);
  if (g.room === 'office' && g.flags.drawerOpen && g.locations.key === 'drawer') ids.push('key');
  if (g.room === 'office' && g.flags.safeOpen && g.locations.card === 'safe') ids.push('card');
  if (g.room === 'laboratory' && g.flags.boxOpen && g.locations.chip === 'box') ids.push('chip');
  return [...new Set(ids)];
}

// Clues the player has ALREADY discovered (only add them to state once revealed; no spoilers).
function knownFacts(g) {
  const f = g.flags, out = [];
  if (f.whiteboardRead) out.push('the safe opens with the exact time the clock stopped');
  if (f.clockSeen) out.push('the clock stopped at 3:14');
  if (f.portraitSeen) out.push('the cat in the portrait is named Pipoca');
  if (f.passwordRevealed && !f.terminalUnlocked) out.push('the terminal password is "pipoca" (entering the word pipoca tries the terminal password)');
  if (f.terminalUnlocked && !f.escaped) out.push('the exit door code is 427 (entering that number uses the exit keypad)');
  return out.length ? out : 'nothing yet';
}

// ------------------------------------------------------------------ data sent to Jev
export function buildCall(g, text) {
  const actions = validActions(g);
  const objs = referenceObjects(g);
  const state = {
    game: 'Text escape room "Dr. Maestro\'s Laboratory." The player can enter free-form commands in English or Portuguese, including slang, abbreviations, typos, and emoji.',
    current_room: ROOMS[g.room].title,
    what_the_player_sees: stripMarkup(describeRoom(g)),
    inventory: g.inventory.length ? g.inventory.map((i) => ITEMS[i].name) : 'empty',
    player_knows: knownFacts(g),
    recent_history: g.history.slice(-3),
    player_command: text,
  };
  const questions = {
    action: {
      type: 'choice',
      instructions: `Which game action does the player's command request: "${text}"? Understand slang, typos, emoji, and English or Portuguese. Use the scene, inventory, and history to resolve pronouns such as "it" or "that". If no action matches, choose impossible_action.`,
      criteria: Object.fromEntries(actions.map((a) => [a.id, a.description])),
    },
    tone: { type: 'choice', instructions: "What is the tone of the player's command?", criteria: TONE },
    absurd: { type: 'choice', instructions: "If the player's command is impossible or outside the game, what kind of thing are they trying to do?", criteria: ABSURD },
    object: {
      type: 'choice',
      instructions: "Which object, item, or character in the scene does the player's command mention or target?",
      criteria: { ...Object.fromEntries(objs.map((id) => [id, OBJ[id].description])), no_object: 'No specific object in the scene' },
    },
  };
  return { state, questions, actions };
}

// ------------------------------------------------------------------ descriptions
export function describeRoom(g) {
  const f = g.flags, L = g.locations;
  if (g.room === 'office') {
    const extra = [];
    if (f.drawerOpen) extra.push(L.key === 'drawer' ? 'The drawer is open, with a **tiny key** glinting inside.' : 'The drawer is open.');
    if (f.safeOpen) extra.push(L.card === 'safe' ? 'The safe is open, with an **access card** inside.' : 'The safe is open and empty.');
    if (f.labDoorOpen) extra.push('The metal door is open.');
    return "**Dr. Maestro's Office.** It smells of cold coffee and genius. There is a messy **desk** with a **drawer**, a scribbled **whiteboard**, a **cat portrait**, a stopped **wall clock**, and a built-in **safe**. A **metal door** with a card reader leads to the laboratory." + (extra.length ? ' ' + extra.join(' ') : '');
  }
  if (g.room === 'laboratory') {
    const extra = [];
    if (g.bip.sulking) extra.push('Bip has its back to you, sulking.');
    else if (f.chipInstalled) extra.push("The chip in Bip's chest glows blue and happy.");
    if (f.boxOpen) extra.push(L.chip === 'box' ? 'The box on the bookcase is open, with a **chip** inside.' : 'The box on the bookcase is open and empty.');
    extra.push(f.exitDoorOpen ? 'The exit door is unlocked.' : 'The exit door is locked.');
    return '**Laboratory.** Vials bubble in colors that should not exist. In the middle of the room, robot **Bip** watches you with LED eyes. There is a **bookcase** full of books and a **small metal box**, a **terminal** asking for a password, and a **reinforced door** leading to the exit.' + ' ' + extra.join(' ');
  }
  return '**Exit Hallway.** Green emergency lighting, a potted **carnivorous plant**, and a **doormat**. At the end of the hallway is the **exit door**, with a **3-digit keypad**. Freedom is just three numbers away.';
}

// ------------------------------------------------------------------ Bip
function bipFace(g) {
  if (g.bip.sulking) return 'back';
  if (g.bip.lastTone === 'funny') return 'laughing';
  if (!g.flags.chipInstalled) return 'confused';
  if (g.bip.lastTone === 'polite') return g.bip.mood >= 80 ? 'love' : 'happy';
  return g.bip.mood >= 70 ? 'happy' : 'neutral';
}
const adjustMood = (g, d) => { g.bip.mood = Math.max(0, Math.min(100, g.bip.mood + d)); };

function bipStage(g) {
  if (g.flags.terminalUnlocked) return 'D';
  if (g.flags.chipInstalled) return 'C';
  if (hasItem(g, 'chip')) return 'B';
  return 'A';
}
const BIP_LINES = {
  A: {
    polite: 'BEEP-BOOP! Such a polite human! Bip would love to help, but Bip forgot everything: the Doctor removed Bip\'s **memory chip**. I think it is in a **box on the bookcase**. I think. Bip cannot remember for sure.',
    neutral: 'BEEP. Memory: empty. The Doctor removed Bip\'s **memory chip**. Likely location: **box on the bookcase**.',
    funny: 'HA-HA-BEEP! Joke processed: 7/10. Bip would laugh more if it had a memory. The Doctor removed Bip\'s **chip**. Check the **bookcase**!',
  },
  B: {
    polite: 'That chip is Bip\'s memory! Please fit it into **Bip\'s chest**. Bip thanks you in advance!',
    neutral: 'Memory chip detected. Install it in Bip\'s **chest compartment**.',
    funny: 'HA-HA! You found my memory! Fit it into my **chest**, but no tickling.',
  },
  C: {
    polite: 'My pleasure, kind human! The terminal password is **pipoca**, the Doctor\'s cat\'s name.',
    neutral: 'Terminal password: **pipoca**. Bip recommends entering it on the terminal.',
    funny: 'Meow-beep! The password is **pipoca**, just like the cat. The Doctor uses it for everything. Even Wi-Fi.',
  },
  D: {
    polite: 'The exit door is open! The keypad code is **4-2-7**. It was a pleasure, human!',
    neutral: 'Exit door code: **4-2-7**. I recommend leaving before the Doctor returns with the bread.',
    funny: '4-2-7! Run, human! If the Doctor comes back, pretend you are an intern!',
  },
};
const BIP_OFFENDED = [
  'BEEP?! Rudeness detected! Bip does not help people who talk like that. 😤 *Bip turns around.*',
  'Processing insult... 100%. Bip is officially **sulking**. *Turns around.*',
];
const BIP_SULKING = {
  polite: 'Bip still has its back to you. *Hmph.* Maybe try an **apology**?',
  neutral: 'Bip still has its back to you. *Hmph.* Maybe try an **apology**?',
  funny: 'Bip will not laugh. Bip is angry. ...Okay, that was a little funny. But **apologize**.',
  rude: 'Bip turned up the volume on its *hmph*. **HMPH.**',
};

// ------------------------------------------------------------------ responses to impossible actions
const IMPOSSIBLE = {
  violence: {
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
  magic: {
    solo: [
      'You close your eyes and try to teleport. You open them. Same place, less dignity.',
      'You try to fly. Gravity, undefeated since forever, wins again.',
      'You try to walk through the wall. The wall politely but firmly says no.',
    ],
  },
  eat_drink: {
    obj: [
      'You think about eating {o}. {O} would rather not be eaten. Technical draw.',
      'You lick {o}. It tastes like dust and defeat. That did not help.',
    ],
    solo: [
      'No eating or drinking in the laboratory. Dr. Maestro\'s rule number one. (Rule number two is "do not touch Bip".)',
      'Your stomach growls. Dr. Maestro went out to buy bread. Escape and go find him.',
    ],
  },
  off_topic: {
    solo: [
      'Good question! But the only question that matters now is: how do you get out of here?',
      'Jev makes quick decisions, but here it only decides things in this laboratory. Focus on escaping!',
      'Noted. I will ask Dr. Maestro when he returns with the bread.',
    ],
  },
  cheating: {
    solo: [
      'Shortcut attempt detected. Jev only chooses from the actions allowed by the game, and "win instantly" is not on the list.',
      'You want the answer handed to you? Dr. Maestro would be proud of your laziness. Try "give me a hint".',
    ],
  },
  party: {
    solo: [
      'You dance alone in the middle of the room. A security camera records everything. You pretend it was a stretch.',
      'You sing at the top of your lungs. The echo answers off-key. The doors are still locked.',
    ],
  },
  give_up: {
    solo: [
      'Give up? Now? Dr. Maestro could return with the bread any minute. Ask for a hint: "help me".',
      'You sit on the floor and take a deep breath. There. Now get up; no door opens itself.',
    ],
  },
  nonsense: {
    solo: [
      'Jev read it, read it again, and concluded: that is not an action in this world. Try something like "look around".',
      'Did your cat walk across the keyboard? Try something like "open the drawer" or "talk to Bip".',
      'You mumble mysterious words. Nothing happens. There are no spells here, only drawers.',
    ],
  },
  not_applicable: {
    obj: ['You try that with {o}. Nothing happens, and {o} seems to judge you in silence.'],
    solo: ['You cannot do that here. You can look, open, pick up, and use things, and talk to anyone nearby.'],
  },
};
const IMPOSSIBLE_SPECIAL = {
  'eat_drink:vials': 'You consider drinking the green liquid. The green liquid considers drinking you back. Better not.',
  'eat_drink:mug': 'You drink the leftover coffee in the mug. It was cold. And from 2019. Instant regret.',
  'violence:vials': 'You think about smashing the vials. They bubble harder, as if to say "try it." You do not.',
  'violence:plant': 'You threaten Dona Gertrudes. She opens her mouth, shows 40 teeth, and you reconsider your choices.',
  'eat_drink:plant': 'You try to bite the carnivorous plant. It tries to bite you first. It is faster.',
  'not_applicable:plant': 'Dona Gertrudes watches you hungrily. Better keep your distance.',
};

const FLAVOR_LINES = {
  polite: ['(You are so polite that even the door is embarrassed.)', '(The narrator appreciates your kindness.)'],
  rude: ['(The narrator noted your rudeness. It does not forget.)', '(Easy. The objects are not to blame.)'],
  funny: ['(The narrator laughed on the inside.)', '(Nice! Too bad the door has no sense of mood.)'],
};
const FLAVOR_BIP = {
  polite: ['Such good manners! Bip approves.', 'Bip likes this human.'],
  rude: ['Watch your language, human.', 'Bip heard that. 😒'],
  funny: ['HA-HA-BEEP.', 'Joke detected. Laughing in binary: 01101000 01100001.'],
};

// ------------------------------------------------------------------ hints
function goal(g) {
  const f = g.flags, L = g.locations;
  if (f.escaped) return null;
  if (g.room === 'exit') return 'keypad';
  if (g.room === 'office') {
    if (!f.drawerOpen && L.key === 'drawer') return 'drawer';
    if (L.key === 'drawer') return 'key';
    if (!f.safeOpen) return !f.whiteboardRead ? 'whiteboard' : !f.clockSeen ? 'clock' : 'safe';
    if (L.card === 'safe') return 'card';
    if (!f.labDoorOpen) return 'lab_door';
    return f.terminalUnlocked ? 'go_exit_far' : 'go_lab';
  }
  if (!f.chipInstalled) {
    if (!f.boxOpen) return L.key !== 'inventory' ? 'fetch_key' : (g.bip.conversations === 0 && !f.bookcaseSeen ? 'bip' : 'box');
    if (L.chip === 'box') return 'chip';
    return 'give_chip';
  }
  if (g.bip.sulking && !f.passwordRevealed) return 'apologize';
  if (!f.terminalUnlocked) return 'terminal';
  return 'go_exit';
}
const HINTS = {
  drawer: ['There is a **drawer** in the desk. Drawers are made to be opened.', 'Open the desk drawer: "open the drawer".'],
  key: ['Something golden is shining inside the drawer.', 'Pick up the tiny key: "pick up the key".'],
  whiteboard: ['There is more than scribbles on the **whiteboard**.', 'Read the whiteboard: "read the whiteboard".'],
  clock: ['The board mentions the time when time stopped. There is a **stopped clock** on the wall…', 'Look at the clock: "what time does it show?".'],
  safe: ['Stopped clock + whiteboard formula = the **safe** code.', 'The clock stopped at 3:14. Enter this on the safe: "enter 314 on the safe".'],
  card: ['Whatever is inside the safe opens something.', 'Pick up the access card: "pick up the card".'],
  lab_door: ['The card reader on the **metal door** looks hungry.', 'Swipe the card at the door: "use the card on the door".'],
  go_lab: ['The **laboratory** is waiting on the other side of the metal door.', 'Go in: "go to the laboratory".'],
  go_exit_far: ['The exit door is in the laboratory.', '"go to the laboratory" and then "go to the exit".'],
  bip: ['Robot **Bip** knows more than it seems. Talk to it.', 'Speak to it: "Bip, can you help me?".'],
  fetch_key: ['The box on the bookcase has a tiny golden lock… and you left something golden in the **office**.', 'Return to the office and pick up the tiny key from the desk drawer.'],
  box: ['There is a small box with a tiny golden lock on the **bookcase**. You are carrying something tiny and golden.', 'Use the key: "open the box with the key".'],
  chip: ['There is a **chip** waiting in the box.', 'Pick up the chip: "pick up the chip".'],
  give_chip: ['Bip has an **empty compartment** in its chest, the size of a chip…', 'Fit the chip into Bip: "put the chip in Bip".'],
  apologize: ['Bip is sulking and will not tell you anything like this.', 'Apologize: "sorry, Bip".'],
  terminal: ['The **terminal** password is the name of a cat. There is a portrait of it in the office, and Bip knows it too.', 'Enter this on the terminal: "enter pipoca on the terminal".'],
  go_exit: ['The **exit door** is unlocked. What are you waiting for?', 'Go to the exit: "go to the exit".'],
  keypad: ['The door code was on the **terminal** screen.', 'Enter the keypad code: "enter 427 on the keypad".'],
};
function giveHint(g) {
  const o = goal(g);
  if (!o) return 'You already escaped! You do not need a hint.';
  const n = (g.hintsByGoal[o] = (g.hintsByGoal[o] || 0) + 1);
  g.stats.hints++;
  return HINTS[o][Math.min(n - 1, 1)];
}

// ------------------------------------------------------------------ clickable examples (change with the game state)
const EXAMPLE_BY_GOAL = {
  drawer: ['look at the desk', 'pull open the drawer'],
  key: ['pick up the tiny key', 'put the key in your pocket 🔑'],
  whiteboard: ['what is written on the board?', 'read the whiteboard'],
  clock: ['what time does this clock show?'],
  safe: ['try opening the safe'],
  card: ['pick up the access card 💳'],
  lab_door: ['swipe the card at the door'],
  go_lab: ['let us go to the laboratory'],
  go_exit_far: ['go back to the laboratory'],
  bip: ['Bip, please help me', 'hey robot, how is it going?'],
  fetch_key: ['go back to the office'],
  box: ['look at the bookcase', 'open the box with the tiny key'],
  chip: ['pick up the chip'],
  give_chip: ['put the chip in Bip'],
  apologize: ['sorry, Bip 🙏'],
  terminal: ['turn on the computer'],
  go_exit: ['let us go to the exit!'],
  keypad: ['enter 4-2-7 on the keypad'],
};
const EXAMPLE_FUN = {
  office: ['kick the safe 🦶', 'eat the mug', 'help me, I am lost', 'what is the capital of France?', 'asdfgh', 'open the door please'],
  laboratory: ['Bip, hurry up, you old tin can!', 'drink the green liquid', 'teleport me out of here', 'do a little dance 💃'],
  exit: ['pet the plant', 'lift the doormat', 'shout for help!!!'],
};
function examplesFor(g) {
  const o = goal(g);
  if (!o) return [];
  let prog = [...(EXAMPLE_BY_GOAL[o] || [])];
  if (o === 'safe' && g.flags.whiteboardRead && g.flags.clockSeen) prog = ['enter 3-1-4 on the safe', ...prog];
  if (o === 'terminal' && g.flags.passwordRevealed) prog = ['enter pipoca on the terminal'];
  let fun = EXAMPLE_FUN[g.room].filter((t) => !(g.bip.sulking && t.includes('old tin can')));
  const k = g.stats.commands % fun.length;
  fun = [...fun.slice(k), ...fun.slice(0, k)].slice(0, 6 - Math.min(3, prog.length));
  return [...prog.slice(0, 3), ...fun];
}

// ------------------------------------------------------------------ execute an action
// ctx = { text, tone, toneProbability, absurdity, object, clicked }
export function execute(g, id, ctx) {
  const f = g.flags, L = g.locations;
  const lines = [];
  const N = (text) => lines.push({ type: 'narrator', text });
  const B = (text) => lines.push({ type: 'bip', text });
  const S = (text) => lines.push({ type: 'success', text });
  let target = validActions(g).find((a) => a.id === id)?.target || null;
  let effect = 'pulse';
  const tone = ctx.toneProbability >= 0.5 ? ctx.tone : 'neutral';

  switch (id) {
    // ---------------- office
    case 'examine_desk':
      N(f.deskSeen ? 'The desk is still a mess. Geniuses do not tidy desks.' + (f.drawerOpen ? ' The drawer is open.' : ' The **drawer** is still closed.')
        : 'Papers covered in calculations, a **mug** that says "WORLD\'S BEST SCIENTIST (according to me)" and a slightly stuck **drawer**.');
      f.deskSeen = true; break;
    case 'open_drawer':
      f.drawerOpen = true; effect = 'open';
      N('You pull the drawer. It creaks, resists, then gives way. Inside: a **tiny golden key**, three paper clips, and a piece of gum from 2019.'); break;
    case 'look_in_drawer':
      N(L.key === 'drawer' ? 'Three paper clips, a piece of gum from 2019, and the **tiny golden key** glinting.' : 'Just three paper clips and a piece of gum from 2019. You think about the gum. No.'); break;
    case 'pick_up_key':
      giveItem(g, 'key'); effect = 'take';
      S('You picked up the **tiny golden key**. Small, shiny, and engraved with a **π**. It must fit some very tiny lock.'); break;
    case 'examine_mug':
      N('The mug says "WORLD\'S BEST SCIENTIST (according to me)". There is some coffee left from yesterday. Or 2019. Hard to tell.'); break;
    case 'read_whiteboard':
      f.whiteboardRead = true;
      N('Among doodles of rockets and a cat, someone wrote in red: **"SAFE = the exact time when time stopped"**. Underneath, in smaller letters: "if you forget, look at the wall, Maestro".'); break;
    case 'examine_portrait':
      f.portraitSeen = true;
      N('An oil portrait of an orange cat with a smug expression. The nameplate reads: **"Pipoca — the real boss of this laboratory"**.'); break;
    case 'examine_clock':
      f.clockSeen = true;
      N('The wall clock stopped at **3:14**. Its hands are perfectly still. Dr. Maestro is such a nerd that even the clock stopped at π.'); break;
    case 'use_safe': {
      const cod = hasPi(ctx.text) ? '314' : digits(ctx.text);
      if (!cod) { N('A steel safe with a **3-digit** keypad. No keyhole, just a code. Try something like "enter 123 on the safe".'); break; }
      g.codes.safe = cod.slice(0, 3);
      if (cod.length !== 3) { N(`The safe keypad accepts exactly **3 digits**. You entered ${cod.length}.`); effect = 'shake'; break; }
      if (cod === '314') {
        f.safeOpen = true; effect = 'open';
        S((hasPi(ctx.text) ? 'You enter **π**. The safe, also a nerd, approves. ' : 'You enter **3-1-4**. ') + '*Click. Click. CLUNK.* The safe door slowly swings open with a dramatic puff of smoke. Inside: an **access card**.');
        break;
      }
      g.stats.safeErrors++; effect = 'shake';
      N(`You enter **${cod}**. *BUZZ.* Red light. The safe remains closed and somehow seems to be mocking you.` + (g.stats.safeErrors >= 2 ? ' (The whiteboard mentions a clock…)' : ''));
      break;
    }
    case 'look_in_safe':
      N(L.card === 'safe' ? "Inside the safe: Dr. Maestro's **access card**." : 'The safe is empty. Only the echo of a "but how?!" remains.'); break;
    case 'pick_up_card':
      giveItem(g, 'card'); effect = 'take';
      S("You picked up the **access card**. In the photo, Dr. Maestro is winking. He's winking in every photo."); break;
    case 'use_lab_door':
      if (!hasItem(g, 'card')) { effect = 'shake'; N('The metal door is locked. The card reader flashes **red**, bored.'); break; }
      f.labDoorOpen = true; effect = 'open';
      S('You swipe the card. *BEEP-BEEP!* **Green** light. The door slides open with a science-fiction movie hiss.');
      goTo(g, 'laboratory');
      N(describeRoom(g));
      B('BEEP-BOOP! Human detected. Bip does not remember who you are. Bip does not remember who Bip is.');
      target = 'bip';
      break;
    case 'go_to_laboratory':
      goTo(g, 'laboratory'); N('You return to the laboratory. ' + describeRoom(g)); target = 'bip'; break;

    // ---------------- laboratory
    case 'talk_to_bip': {
      g.bip.conversations++;
      if (g.bip.sulking) { B(BIP_SULKING[tone] || BIP_SULKING.neutral); if (tone === 'rude') adjustMood(g, -10); break; }
      if (tone === 'rude') { g.bip.sulking = true; g.bip.lastTone = 'rude'; adjustMood(g, -25); effect = 'shake'; B(pick(g, 'bipOffended', BIP_OFFENDED)); break; }
      g.bip.lastTone = tone; adjustMood(g, tone === 'polite' ? 15 : tone === 'funny' ? 10 : 0);
      const stage = bipStage(g);
      B(BIP_LINES[stage][tone] || BIP_LINES[stage].neutral);
      if (stage === 'C') f.passwordRevealed = true;
      break;
    }
    case 'apologize_to_bip':
      g.bip.sulking = false; g.bip.lastTone = 'polite'; adjustMood(g, 20);
      B('*Bip slowly turns around.* Apology accepted. Bip is an advanced robot.' + (f.chipInstalled && !f.terminalUnlocked ? ' And since you asked so nicely: the terminal password is **pipoca**.' : ''));
      if (f.chipInstalled) f.passwordRevealed = true;
      break;
    case 'examine_bip':
      N(f.chipInstalled ? 'Bip is about the size of a medium dog, with a screen for a face and little wheels. The **memory chip** in its chest glows blue and happy.'
        : 'Bip is about the size of a medium dog, with a screen for a face and little wheels. There is an **empty compartment** the size of a chip in its chest.');
      if (g.bip.sulking) N('It has its back to you. You can hear a quiet *hmph*.');
      break;
    case 'give_chip_to_bip':
      consumeItem(g, 'chip'); f.chipInstalled = true; effect = 'open';
      if (g.bip.sulking) {
        N('You fit the chip into Bip\'s chest. It shakes, blinks, and makes a noise like a modem from 1998.');
        B('**MEMORY RESTORED.** Bip remembered everything, including how rude you were. No apology, no password. 😤');
      } else {
        N('You fit the chip into Bip\'s chest. It shakes, blinks, and makes a noise like a modem from 1998…');
        B('**MEMORY RESTORED!** Bip remembered everything! The terminal password is **pipoca**, the Doctor\'s cat\'s name. He uses that password for EVERYTHING.');
        f.passwordRevealed = true; g.bip.lastTone = 'polite'; adjustMood(g, 15);
      }
      break;
    case 'examine_bookcase':
      f.bookcaseSeen = true;
      N('Books such as "Quantum Physics for Cats", "How to Escape from Laboratories — vol. 2", and "Bread: A Passion". On one shelf sits a **small metal box** with a tiny golden lock.'
        + (f.boxOpen ? (L.chip === 'box' ? ' The box is open, with a **chip** inside.' : ' The box is open and empty.') : ''));
      break;
    case 'open_box':
      f.bookcaseSeen = true;
      if (!hasItem(g, 'key')) { effect = 'shake'; N('Locked. The lock is tiny and golden, just the size of a tiny key. A tiny golden key, perhaps.' + (L.key === 'drawer' ? ' (You saw something like that in the office…)' : '')); break; }
      consumeItem(g, 'key'); f.boxOpen = true; effect = 'open';
      S('The tiny golden key fits perfectly. *Click.* Inside the box, on a little velvet pillow, sits a **memory chip** labeled "BIP MEMORY — DO NOT LOSE (again)." The tiny key gets stuck in the lock.');
      break;
    case 'look_in_box':
      N(L.chip === 'box' ? 'The **memory chip** is in the box, on a little velvet pillow.' : 'The box is empty. The little velvet pillow looks sad.'); break;
    case 'pick_up_chip':
      giveItem(g, 'chip'); effect = 'take';
      S('You picked up the **memory chip**. Bip looks at the chip. The chip looks at Bip. A moving moment.'); break;
    case 'use_terminal': {
      const t = passwordAttempt(ctx.text);
      if (!t) {
        N('The screen flashes: **PASSWORD: ______** (6 letters). In tiny print underneath: ' + (f.chipInstalled ? '"Hint: ask Bip."' : '"Hint: ask Bip. Oh, right: Bip has no memory."') + ' To try one, enter something like "type banana on the terminal".');
        break;
      }
      if (!t.ok) { g.stats.passwordErrors++; effect = 'shake'; N(`You enter **${t.palavra}**. *BZZZT.* INCORRECT PASSWORD. The terminal displays an ASCII cat laughing: (=^･ω･^=)`); break; }
      f.terminalUnlocked = true; f.exitDoorOpen = true; f.passwordRevealed = true; effect = 'open';
      S('You enter **pipoca**. *TADAAA!* **ACCESS GRANTED.** The screen reads: "• Buy food for Pipoca • Fix Bip • Exit door code: **4-2-7** (DO NOT FORGET AGAIN)." A heavy *clunk* echoes: the **exit door** unlocks!');
      break;
    }
    case 'read_terminal':
      N('The terminal screen reads: "• Buy food for Pipoca • Fix Bip • Exit door code: **4-2-7** (DO NOT FORGET AGAIN)."'); break;
    case 'examine_vials':
      N('Vials bubble in green, purple, and a color you have never seen. One is labeled **"DO NOT DRINK (seriously, Maestro)"**.'); break;
    case 'use_exit_door':
      effect = 'shake'; N('The reinforced door is locked. A thick cable connects the lock to the **terminal**. No password, no way out.'); break;
    case 'go_exit':
      goTo(g, 'exit'); effect = 'open';
      N('You pass through the reinforced door. ' + describeRoom(g)); target = 'keypad'; break;
    case 'go_back_to_office':
      goTo(g, 'office'); N('You return to the office. Nothing has changed. The coffee is still cold.'); target = null; break;

    // ---------------- exit
    case 'use_exit_keypad': {
      const cod = digits(ctx.text);
      if (!cod) { N('A **3-digit** keypad. Someone scribbled on it: "the code is on the terminal, genius".'); break; }
      g.codes.lines = cod.slice(0, 3);
      if (cod.length !== 3) { effect = 'shake'; N(`The keypad accepts exactly **3 digits**. You entered ${cod.length}.`); break; }
      if (cod !== '427') { g.stats.exitErrors++; effect = 'shake'; N(`You enter **${cod}**. *FOOOOM!* A game-show buzzer. Wrong.` + (g.stats.exitErrors >= 2 ? ' (The code was on the terminal screen…)' : '')); break; }
      f.escaped = true; g.endedAt = Date.now(); effect = 'escape'; target = 'keypad';
      S('You enter **4-2-7**. *Click… CLUNK… CREEEEAK.* The door opens and sunlight floods the hallway. Outside, Dr. Maestro stands holding a bag of bread, stunned: "But… how?!" You take a cheese bread roll from his bag and walk away. **YOU ESCAPED!** 🎉');
      break;
    }
    case 'examine_plant':
      N('A carnivorous plant named (according to its little sign) **Dona Gertrudes**. It looks hungry. You decide not to pet it.'); break;
    case 'examine_doormat':
      N('The doormat says **"COME BACK SOON"**. Underneath it: nothing. Who hides a key under a doormat in 2026?'); break;
    case 'go_back_to_laboratory':
      goTo(g, 'laboratory'); N('You return to the laboratory. ' + (g.bip.sulking ? 'Bip pretends not to see you.' : 'Bip waves both little hands.')); target = 'bip'; break;

    // ---------------- generic actions
    case 'look_around': N(describeRoom(g)); target = null; break;
    case 'check_inventory':
      target = null;
      N(g.inventory.length ? 'You are carrying: ' + g.inventory.map((i) => `${ITEMS[i].emoji} **${ITEMS[i].name}**`).join(', ') + '.' : 'Your pockets are empty. Not even a piece of gum.'); break;
    case 'examine_item': {
      target = null;
      const it = g.inventory.includes(ctx.object) ? ctx.object : g.inventory.length === 1 ? g.inventory[0] : null;
      if (it) N(`${ITEMS[it].emoji} **${ITEMS[it].short}.** ${ITEMS[it].description}`);
      else N(g.inventory.length ? 'You are carrying: ' + g.inventory.map((i) => `${ITEMS[i].emoji} **${ITEMS[i].name}**`).join(', ') + '.' : 'Your pockets are empty.');
      break;
    }
    case 'ask_for_hint':
      target = null; lines.push({ type: 'hint', text: giveHint(g) }); break;
    default: { // impossible_action
      g.stats.impossible++;
      const cat = ABSURD[ctx.absurd] ? ctx.absurd : 'not_applicable';
      const obj = OBJ[ctx.object] && referenceObjects(g).includes(ctx.object) ? ctx.object : null;
      target = obj; effect = cat === 'violence' ? 'shake' : 'pulse';
      if (obj === 'bip' && (cat === 'violence' || tone === 'rude') && g.room === 'laboratory') {
        g.bip.sulking = true; g.bip.lastTone = 'rude'; adjustMood(g, -25); effect = 'shake';
        N('You charge at Bip. It dodges with a grace you would not expect from a robot on wheels.');
        B('Assault recorded in 4K. Bip is **sulking**. 😤');
        break;
      }
      const special = obj && IMPOSSIBLE_SPECIAL[`${cat}:${obj}`];
      if (special) { N(special); break; }
      const bank = IMPOSSIBLE[cat];
      if (obj && bank.obj && !OBJ[obj].pl) N(fillTemplate(pick(g, 'imp:' + cat + ':obj', bank.obj), obj));
      else N(pick(g, 'imp:' + cat, bank.solo || IMPOSSIBLE.not_applicable.solo));
    }
  }

// Small reactions to TONE (the other half of Jev's decision): Bip in the laboratory, narrator elsewhere.
  const strongTone = ctx.toneProbability >= 0.75 && ctx.tone !== 'neutral';
  const bipAction = ['talk_to_bip', 'apologize_to_bip', 'give_chip_to_bip'].includes(id);
  if (strongTone && !bipAction && id !== 'impossible_action' && !f.escaped && g.stats.commands - g.flavor >= 3) {
    g.flavor = g.stats.commands;
    if (g.room === 'laboratory' && !g.bip.sulking) {
      B(pick(g, 'flavorBip:' + ctx.tone, FLAVOR_BIP[ctx.tone]));
      g.bip.lastTone = ctx.tone; adjustMood(g, ctx.tone === 'rude' ? -10 : 5);
    } else {
      lines.push({ type: 'flavor', text: pick(g, 'flavor:' + ctx.tone, FLAVOR_LINES[ctx.tone]) });
    }
  }
  return { lines, target, effect };
}

// ------------------------------------------------------------------ end of game
const TITLES = {
  polite: '🎩 Laboratory Diplomat',
  funny: '🤡 Comedian on Duty',
  rude: '😤 Rude, but Efficient',
  neutral: '🤖 Almost a Robot',
};
export function gameSummary(g) {
  const tones = g.tones;
  const nonNeutral = Object.entries(tones).filter(([k]) => k !== 'neutral').sort((a, b) => b[1] - a[1]);
  const dominantTone = nonNeutral[0] && nonNeutral[0][1] >= 2 ? nonNeutral[0][0] : 'neutral';
  const latencies = g.latencies.length ? Math.round(g.latencies.reduce((a, b) => a + b, 0) / g.latencies.length) : null;
  return {
    time_ms: (g.endedAt || Date.now()) - g.startedAt,
    commands: g.stats.commands,
    hints: g.stats.hints,
    accuracy: g.stats.commands ? (g.stats.commands - g.stats.questions) / g.stats.commands : 1,
    title: TITLES[dominantTone],
    tones,
    avg_latency_ms: latencies,
    cost: g.cost,
    decisions: g.latencies.length,
    ranked: g.ranked,
  };
}

// ------------------------------------------------------------------ public view (what the browser receives)
export function publicView(g) {
  return {
    room: g.room,
    roomName: ROOMS[g.room].title,
    roomNumber: ROOMS[g.room].n,
    flags: { ...g.flags, keyInDrawer: g.locations.key === 'drawer', cardInSafe: g.locations.card === 'safe', chipInBox: g.locations.chip === 'box' },
    inventory: g.inventory.map((id) => ({ id, name: ITEMS[id].short, emoji: ITEMS[id].emoji })),
    bip: { mood: g.bip.mood, sulking: g.bip.sulking, face: bipFace(g) },
    visited: g.visited,
    stats: { commands: g.stats.commands, hints: g.stats.hints, startedAt: g.startedAt, endedAt: g.endedAt, now: Date.now() },
    examples: examplesFor(g),
    actions: validActions(g).map((a) => a.id),
    codes: g.codes,
    pendingChoice: g.pendingChoice ? g.pendingChoice.options.map((id) => ({ id, label: g.pendingChoice.labels[id] })) : null,
    endedAt: g.flags.escaped ? gameSummary(g) : null,
  };
}
