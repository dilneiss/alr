// Expands the 100+ stories into catalog items: characters, animals, accessories, and clothes.
// Each character becomes a drawn body (archetype) with its own identity (clothing color),
// each animal becomes the cut-out sticker, and the story objects enter as props.
import { HISTORIAS, ARQUETIPOS, ehAnimal, emojiDe } from './historias-100.mjs';

// archetype → drawn body from bonecos.js
export const ARQ_CORPO = {
  crianca_f: 'menina',
  crianca_m: 'menino',
  princesa: 'menina',
  principe: 'menino',
  rainha: 'vovo',
  rei: 'apresentador',
  velho: 'mago',
  idosa: 'vovo',
  bruxa: 'bruxa',
  fada: 'fada',
  campones: 'aldeao',
  cacador: 'guerreiro',
  guerreiro: 'guerreiro',
  mago: 'mago',
  gigante: 'aldeao',
  anao: 'aldeao',
  sereia: 'sereia',
  criatura: 'fantasma',
  pirata: 'pirata',
  robo: 'robo',
  astronauta: 'astronauta',
  heroi: 'heroi',
  sapo: 'sapo',
  unicornio: 'unicornio',
  esqueleto: 'esqueleto',
  zumbi: 'zumbi',
  aldeao: 'aldeao',
  leao: 'leao',
  barco: 'barco',
};

// emojis without a file in the repo replaced by existing equivalents
export const EMOJI_ALT = {
  '🐽': '🐷',
  '🐱': '🐈',
  '🐀': '🐭',
  '🐁': '🐭',
  '🧿': '🧶',
};

export const codigoEmoji = (e) =>
  [...(EMOJI_ALT[e] || e)].map((c) => c.codePointAt(0).toString(16)).filter((x) => x !== 'fe0f').join('-');

// body id per character, for the COMPOSITE in bonecos.js
export const CORPO_POR_ID = {};

const vistos = new Set();
const itens = [];

const limpa = (s) => String(s || '').trim();
// the engine only accepts [a-z0-9_] keys: an accented id (e.g. "irmã_feia_1") invalidates the whole move
const slug = (s) => limpa(s).toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '');

for (const [idHist, titulo, origem, cenario, elenco, objetos] of HISTORIAS) {
  for (const [idBruto, nome, arq, cor, ...apelidos] of elenco) {
    const id = slug(idBruto);
    if (!id || vistos.has(id)) continue;
    vistos.add(id);
    const animal = ehAnimal(arq);
    if (!animal) {
      const corpo = ARQ_CORPO[arq];
      if (!corpo) throw new Error(`história ${idHist}: arquétipo "${arq}" sem corpo mapeado`);
      CORPO_POR_ID[id] = corpo;
    }
    const a = ARQUETIPOS[arq];
    itens.push({
      id,
      nome,
      tipo: 'personagem',
      img: animal ? `emoji/${codigoEmoji(emojiDe(arq))}.svg` : `${ARQ_CORPO[arq] === 'menina' ? 'menina' : ARQ_CORPO[arq]}.png`,
      // an animal without a declared archetype uses animal height; a humanoid uses person height
      altura: a ? a.altura : animal ? 110 : 172,
      olha: a ? a.olha : animal ? 'esq' : 'frente',
      historia: titulo,
      ...(cor ? { cor } : {}),
      apelidos: [...new Set([nome, ...apelidos.map(limpa).filter(Boolean), titulo])],
    });
  }
  for (const obj of objetos || []) {
    const idObj = 'h_' + slug(obj);
    if (idObj === 'h_' || vistos.has(idObj)) continue;
    vistos.add(idObj);
    itens.push({
      id: idObj,
      nome: obj,
      tipo: 'objeto',
      img: 'emoji/1f4e6.svg',
      altura: 96,
      olha: 'frente',
      historia: titulo,
      apelidos: [obj, titulo],
    });
  }
}

export const CATALOGO_HISTORIAS = itens;

// the stories themselves, so Jev knows which tale the person is talking about
export const HISTORIAS_JEV = HISTORIAS.map(([id, titulo, origem, cenario, elenco]) => ({
  id,
  titulo,
  origem,
  cenario,
  elenco: elenco.map(([eid, nome]) => ({ id: slug(eid), nome })),
  apelidos: [titulo, titulo.replace(/^(os|as|o|a)\s+/i, '')],
}));
