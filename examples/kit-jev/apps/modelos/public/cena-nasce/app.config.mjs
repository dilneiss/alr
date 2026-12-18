// Speak and the Scene Appears — you tell a story out loud and it turns into a cartoon on the spot: on every pause in the speech,
// ONE call to Jev decides the place, the time of day, the weather, the mood of the scene, who is on stage (a "yes or no" per character
// and object of the catalog) and what each one is doing. To adapt: replace the CATALOGO (and the images in assets/) and the
// LUGARES with yours — characters of a book, products of a shop window, pieces of a lesson: the screen only draws what exists.
// Where to change: this file (catalog, questions and tests) · cenarios.js (the drawing of each place) · bonecos.js (the drawn
// body of whoever is only a head in the emoji) · palco.js (the screen and the demo) · clima.js (rain, snow, wind, lightning).

import { CATALOGO_EXTRA } from './catalogo-extra.mjs';
import { CATALOGO_MARKETING } from './catalogo-marketing.mjs';
import { ACOES_100 } from './catalogo-acoes-100.mjs';
import { EXPRESSOES_100 } from './catalogo-expressoes-100.mjs';
import { CATALOGO_HISTORIAS, HISTORIAS_JEV } from './historias-catalogo.mjs';

// ---------- the catalog: who can come on stage ----------
// apelidos = other names that count for the same character (they go to Jev and the screen uses them to find who was mentioned)
// img = file in assets/ · altura = size on stage (units of the stage, which is 900 tall) · olha = where the
// image looks ('esq' | 'dir' | 'frente') · voa = floats even when still · fundo = big object, stays behind everyone ·
// veiculo = instead of an action, "still or moving"
const CATALOGO_BASE = [
  // personagens
  { id: 'menina', nome: 'menina', tipo: 'personagem', img: 'menina.png', altura: 172, olha: 'frente', apelidos: ['garota', 'garotinha', 'menininha', 'princesa', 'filha', 'meninas'] },
  { id: 'menino', nome: 'menino', tipo: 'personagem', img: 'menino.png', altura: 172, olha: 'frente', apelidos: ['garoto', 'garotinho', 'menininho', 'príncipe', 'filho', 'meninos', 'moleque'] },
  { id: 'vovo', nome: 'vovó', tipo: 'personagem', img: 'vovo.png', altura: 168, olha: 'frente', apelidos: ['avó', 'vó', 'velhinha', 'vovozinha', 'senhora idosa'] },
  { id: 'cachorro', nome: 'cachorro', tipo: 'personagem', img: 'cachorro.png', altura: 118, olha: 'esq', apelidos: ['cachorrinho', 'cão', 'cãozinho', 'cadela', 'cachorra', 'totó', 'filhote', 'au-au', 'cachorros'] },
  { id: 'gato', nome: 'gato', tipo: 'personagem', img: 'gato.png', altura: 112, olha: 'esq', apelidos: ['gata', 'gatinho', 'gatinha', 'bichano', 'gatos'] },
  { id: 'dragao', nome: 'dragão', tipo: 'personagem', img: 'dragao.png', altura: 236, olha: 'esq', apelidos: ['dragãozinho', 'dragoa', 'dragões', 'bicho que cospe fogo'] },
  { id: 'robo', nome: 'robô', tipo: 'personagem', img: 'robo.png', altura: 176, olha: 'frente', apelidos: ['robozinho', 'androide', 'robôs'] },
  { id: 'alienigena', nome: 'alienígena', tipo: 'personagem', img: 'alienigena.png', altura: 160, olha: 'frente', apelidos: ['ET', 'E.T.', 'extraterrestre', 'marciano', 'homenzinho verde', 'alien', 'alienígenas'] },
  { id: 'fantasma', nome: 'fantasma', tipo: 'personagem', img: 'fantasma.png', altura: 150, olha: 'frente', voa: true, apelidos: ['fantasminha', 'assombração', 'fantasmas'] },
  { id: 'pirata', nome: 'pirata', tipo: 'personagem', img: 'pirata.png', altura: 180, olha: 'frente', apelidos: ['capitão pirata', 'corsário', 'piratas', 'capitão'] },
  { id: 'astronauta', nome: 'astronauta', tipo: 'personagem', img: 'astronauta.png', altura: 178, olha: 'frente', apelidos: ['cosmonauta', 'astronautas'] },
  { id: 'sereia', nome: 'sereia', tipo: 'personagem', img: 'sereia.png', altura: 176, olha: 'frente', apelidos: ['sereiazinha', 'sereias'] },
  { id: 'unicornio', nome: 'unicórnio', tipo: 'personagem', img: 'unicornio.png', altura: 160, olha: 'esq', apelidos: ['cavalo com chifre', 'unicórnios'] },
  { id: 'dinossauro', nome: 'dinossauro', tipo: 'personagem', img: 'dinossauro.png', altura: 214, olha: 'esq', apelidos: ['dino', 'tiranossauro', 'T-rex', 'dinossauros'] },
  { id: 'coruja', nome: 'coruja', tipo: 'personagem', img: 'coruja.png', altura: 112, olha: 'frente', apelidos: ['corujinha', 'mocho', 'corujas'] },
  { id: 'macaco', nome: 'macaco', tipo: 'personagem', img: 'macaco.png', altura: 128, olha: 'esq', apelidos: ['macaquinho', 'mico', 'macaca', 'chimpanzé', 'macacos'] },
  { id: 'leao', nome: 'leão', tipo: 'personagem', img: 'leao.png', altura: 150, olha: 'frente', apelidos: ['leoa', 'leãozinho', 'rei da selva', 'leões'] },
  { id: 'sapo', nome: 'sapo', tipo: 'personagem', img: 'sapo.png', altura: 96, olha: 'frente', apelidos: ['sapinho', 'rã', 'perereca', 'sapos'] },
  { id: 'pinguim', nome: 'pinguim', tipo: 'personagem', img: 'pinguim.png', altura: 120, olha: 'frente', apelidos: ['pinguinzinho', 'pinguins'] },
  { id: 'bruxa', nome: 'bruxa', tipo: 'personagem', img: 'bruxa.png', altura: 184, olha: 'frente', apelidos: ['bruxinha', 'feiticeira', 'bruxas'] },
  { id: 'mago', nome: 'mago', tipo: 'personagem', img: 'mago.png', altura: 186, olha: 'frente', apelidos: ['feiticeiro', 'bruxo', 'mágico', 'magos'] },
  { id: 'fada', nome: 'fada', tipo: 'personagem', img: 'fada.png', altura: 150, olha: 'frente', voa: true, apelidos: ['fadinha', 'fada-madrinha', 'fadas'] },
  { id: 'super_heroi', nome: 'super-herói', tipo: 'personagem', img: 'super_heroi.png', altura: 180, olha: 'frente', apelidos: ['super-heroína', 'herói', 'heroína', 'super-heróis'] },
  { id: 'zumbi', nome: 'zumbi', tipo: 'personagem', img: 'emoji/1f9df.svg', altura: 176, olha: 'frente', apelidos: ['zumbis', 'zombie', 'morto-vivo', 'mortos-vivos'] },
  { id: 'esqueleto', nome: 'esqueleto', tipo: 'personagem', img: 'emoji/1f480.svg', altura: 176, olha: 'frente', apelidos: ['esqueletos', 'skeleton', 'homem de ossos'] },
  // objetos
  { id: 'castelo', nome: 'castelo', tipo: 'objeto', img: 'castelo.png', altura: 330, olha: 'frente', fundo: true, apelidos: ['palácio', 'castelos'] },
  { id: 'casa', nome: 'casa', tipo: 'objeto', img: 'casa.png', altura: 250, olha: 'frente', fundo: true, apelidos: ['casinha', 'cabana', 'casas'] },
  { id: 'arvore', nome: 'árvore', tipo: 'objeto', img: 'arvore.png', altura: 300, olha: 'frente', fundo: true, apelidos: ['arvorezinha', 'árvores', 'macieira', 'pé de manga'] },
  { id: 'palmeira', nome: 'palmeira', tipo: 'objeto', img: 'palmeira.png', altura: 320, olha: 'frente', fundo: true, apelidos: ['coqueiro', 'palmeiras', 'coqueiros'] },
  { id: 'barco', nome: 'barco', tipo: 'objeto', img: 'barco.png', altura: 210, olha: 'frente', fundo: true, veiculo: ['parado', 'andando'], apelidos: ['barquinho', 'navio', 'veleiro', 'caravela', 'canoa', 'barcos'] },
  { id: 'foguete', nome: 'foguete', tipo: 'objeto', img: 'foguete.png', altura: 240, olha: 'frente', fundo: true, veiculo: ['parado', 'voando'], apelidos: ['nave espacial', 'espaçonave', 'nave', 'foguetes'] },
  { id: 'disco_voador', nome: 'disco voador', tipo: 'objeto', img: 'disco_voador.png', altura: 170, olha: 'frente', fundo: true, veiculo: ['parado', 'voando'], apelidos: ['OVNI', 'nave alienígena', 'discos voadores'] },
  { id: 'carro', nome: 'carro', tipo: 'objeto', img: 'carro.png', altura: 130, olha: 'esq', veiculo: ['parado', 'andando', 'correndo'], apelidos: ['carrinho', 'automóvel', 'carros', 'táxi'] },
  { id: 'bolo', nome: 'bolo', tipo: 'objeto', img: 'bolo.png', altura: 96, olha: 'frente', apelidos: ['bolinho', 'torta', 'bolo de aniversário', 'bolos'] },
  { id: 'presente', nome: 'presente', tipo: 'objeto', img: 'presente.png', altura: 88, olha: 'frente', apelidos: ['caixa de presente', 'embrulho', 'presentes'] },
  { id: 'bau', nome: 'baú de tesouro', tipo: 'objeto', img: 'bau.svg', altura: 96, olha: 'frente', apelidos: ['baú', 'tesouro', 'arca do tesouro', 'baús'] },
  { id: 'balao', nome: 'balão', tipo: 'objeto', img: 'balao.png', altura: 150, olha: 'frente', voa: true, apelidos: ['bexiga', 'balões', 'bola de gás'] },
  { id: 'flor', nome: 'flor', tipo: 'objeto', img: 'flor.png', altura: 92, olha: 'frente', apelidos: ['flores', 'florzinha', 'girassol', 'tulipa', 'rosa', 'margarida'] },
  { id: 'cogumelo', nome: 'cogumelo', tipo: 'objeto', img: 'cogumelo.png', altura: 78, olha: 'frente', apelidos: ['cogumelos'] },
  { id: 'boneco_neve', nome: 'boneco de neve', tipo: 'objeto', img: 'boneco_neve.png', altura: 160, olha: 'frente', apelidos: ['bonecos de neve'] },
];

// ---------- the places (scenery drawn on screen) and the rest of the closed list ----------
// ---------- the places: derived from cenarios-variantes.js ----------
// A single list. Name and icon come from the base; the `desc` matches what the person says with the right variant
// (first the base words, then the variant triggers).
import { VARIANTES } from './cenarios-variantes.js';

const NOME_BASE = {
  campo: ['Field', '🌾'],
  praia: ['Beach', '🏖️'],
  floresta: ['Forest', '🌳'],
  cidade: ['City', '🏙️'],
  espaco: ['Space', '🪐'],
  fundo_do_mar: ['Bottom of the sea', '🐠'],
  castelo: ['Castle', '🏰'],
  deserto: ['Desert', '🏜️'],
  montanha: ['Mountain', '⛰️'],
  fazenda: ['Farm', '🐄'],
  escola: ['School', '🏫'],
  casa_quarto: ['House', '🏠'],
  nether: ['Nether', '🔥'],
  the_end: ['The End', '🔮'],
  mina_caverna: ['Mine or cave', '⛏️'],
  galpao_hubiss: ['Hubiss warehouse', '🏢'],
  loja_celit: ['CELIT store and repair shop', '📱'],
  datacenter_datasnap: ['DataSnap data center', '⚡'],
  clinica_qualhora: ['QualHora clinic', '⏰'],
};

const DESC_BASE = {
  campo: 'open field: grass, hill, big sky',
  praia: 'beach or sea: seaside, sand, waves, island, sailing on the sea',
  floresta: 'forest: woods, grove, jungle, trail among the trees',
  cidade: 'city: street, avenue, buildings, square, shop, traffic',
  espaco: 'outer space: up there, among the stars, another planet, the Moon, Mars',
  fundo_do_mar: 'bottom of the sea: underwater, coral reef, fish down there',
  castelo: 'castle: kingdom, palace, princess tower, king hall',
  deserto: 'desert: sand dunes with no sea, oasis, cacti, camels',
  montanha: 'mountain: peak, range, North Pole, snow, igloo, ski slope',
  fazenda: 'farm: smallholding, field, barn, corral, vegetable garden, plantation, cows and chickens',
  escola: 'school: classroom, break time, class, teacher, blackboard',
  casa_quarto: 'inside a house: bedroom, bed, living room, kitchen, bathroom, bedtime',
  nether: 'nether: lava hell, nether fortress, red world, black rock',
  the_end: 'the end: the end dimension, dragon island, obsidian tower',
  mina_caverna: 'mine or cave: underground, below the ground, ores, torches and rails',
  galpao_hubiss: 'hubiss warehouse: logistics warehouse, e-commerce, box conveyor, parcels',
  loja_celit: 'celit store: phone shop, repair shop, workbench, repair',
  datacenter_datasnap: 'datasnap data center: servers, logs, telemetry, racks',
  clinica_qualhora: 'qualhora clinic: reception, appointments, consultations, waiting room',
};

// triggers: what the person says to pick the variant
const GATILHO = {
  campo_florido: 'full of flowers, flowers everywhere',
  floresta_outono: 'autumn, dry leaves, all orange and yellow',
  floresta_encantada: 'enchanted, magic, glowing mushrooms, fireflies',
  floresta_queimada: 'burnt, black trees, smoke, after the fire',
  praia_deserta: 'empty, deserted, no one around',
  praia_cheia: 'crowded, busy, beach umbrella, summer',
  praia_rochosa: 'rocks in the water, rocky shore, cliffs, boulders',
  deserto_dunas: 'only dunes, sand to the horizon',
  deserto_oasis: 'oasis, palm trees in the desert, water among the sand',
  montanha_pico_gelado: 'frozen peak, top of the mountain, lots of ice',
  cidade_vilarejo: 'village, small town, little houses',
  cidade_metropole: 'metropolis, big city, skyscrapers',
  castelo_em_festa: 'party in the castle, bunting, celebration',
  castelo_ruinas: 'in ruins, broken castle, abandoned',
  espaco_lua: 'on the Moon, craters, lunar soil',
  espaco_planeta_alienigena: 'alien planet, another world, crystals',
  espaco_nebulosa: 'nebula, colourful cloud in space',
  fundo_do_mar_recife: 'coral reef, colourful corals',
  fundo_do_mar_fossa: 'trench, dark bottom, very deep',
  escola_sala_de_aula: 'classroom, inside the room, desks',
  escola_vazia_de_ferias: 'empty school, holidays, nobody at school',
  casa_sala: 'in the living room, sofa, television',
  casa_cozinha: 'in the kitchen, stove, pan',
  casa_banheiro: 'in the bathroom, bathtub, brushing teeth',
  fazenda_curral: 'corral, no loose animals, empty',
  nether_fortaleza: 'nether fortress, torches, nether bricks',
  the_end_ilha_do_dragao: 'dragon island, nobody else',
  mina_cavando: 'digging, pickaxe in hand',
  mina_caverna_trilhos: 'rails, mine rail, minecart',
  galpao_hubiss_black_friday: 'black friday, peak of orders, lots of boxes',
  galpao_hubiss_esteira_parada: 'conveyor stopped, empty warehouse',
  datacenter_datasnap_pane_nos_servidores: 'outage, everything beeping, server with a problem',
  clinica_qualhora_sala_de_espera_cheia: 'waiting room full, lots of people waiting',
};

export const LUGARES = Object.entries(VARIANTES).map(([id, v]) => {
  const [nome, icone] = NOME_BASE[v.base] || [v.base, '📍'];
  const sufixo = id === v.base ? '' : ' — ' + id.slice(v.base.length + 1).replace(/_/g, ' ');
  const base = DESC_BASE[v.base] || v.base;
  const g = GATILHO[id];
  return { id, nome: nome + sufixo, icone, desc: g ? base + '; ' + g : base };
});
const HORAS = [
  { id: 'amanhecer', nome: 'Dawn', icone: '🌅', desc: 'dawn: sunrise, early morning, very early, the rooster crowed' },
  { id: 'dia', nome: 'Day', icone: '☀️', desc: 'day: morning, noon, afternoon, sunny day, bright day, the next day, another day' },
  { id: 'entardecer', nome: 'Dusk', icone: '🌇', desc: 'dusk: late afternoon, sunset, the sun going down, getting dark' },
  { id: 'noite', nome: 'Night', icone: '🌙', desc: 'night: at night, midnight, moon in the sky, dark sky, bedtime' },
];
const CLIMAS = [
  { id: 'limpo', nome: 'Clear weather', icone: '🌤️', desc: 'good weather: clear sky, sun shining, starry sky, the rain or the snow stopped, the sky opened up' },
  { id: 'nublado', nome: 'Cloudy', icone: '☁️', desc: 'cloudy: grey sky, lots of clouds, no rain' },
  { id: 'chuva', nome: 'Rain', icone: '🌧️', desc: 'rain: light rain, drizzle, it started to rain, drops' },
  { id: 'tempestade', nome: 'Storm', icone: '⛈️', desc: 'storm: thunder, lightning, bolt, thunderstorm' },
  { id: 'neve', nome: 'Snow', icone: '❄️', desc: 'snow: snowing, snowflakes, snowfall, everything white with snow' },
  { id: 'vento', nome: 'Wind', icone: '🌬️', desc: 'wind: strong wind, it started to blow, blew a lot, leaves flying, hurricane' },
  { id: 'garoa', nome: 'Drizzle', icone: '🌦️', desc: 'drizzle: thin rain, mizzle, light drops, almost stopping' },
  { id: 'granizo', nome: 'Hail', icone: '🧊', desc: 'hail: ice stones falling from the sky, hail shower' },
  { id: 'nevasca', nome: 'Snowstorm', icone: '🌨️', desc: 'snowstorm: heavy snow with wind, snow storm, snow swirling' },
  { id: 'neblina', nome: 'Fog', icone: '🌫️', desc: 'fog: mist, everything hazy, cannot see far' },
  { id: 'vendaval', nome: 'Gale', icone: '💨', desc: 'gale: very strong fast wind, almost taking everything away' },
  { id: 'furacao', nome: 'Hurricane', icone: '🌀', desc: 'hurricane: storm spinning, wind in circles, everything flying with rain' },
  { id: 'tornado', nome: 'Tornado', icone: '🌪️', desc: 'tornado: funnel of wind coming down from the sky and spinning, huge whirlwind' },
  { id: 'tempestade_areia', nome: 'Sandstorm', icone: '🏜️', desc: 'sandstorm: sand flying, orange dust, desert where you cannot see anything' },
  { id: 'geada', nome: 'Frost', icone: '🥶', desc: 'frost: freezing cold, ice on plants, everything white with cold' },
  { id: 'calor', nome: 'Scorching heat', icone: '🥵', desc: 'scorching heat: blazing sun, very hot, hot air shimmering, sweltering day' },
  { id: 'aurora', nome: 'Aurora borealis', icone: '🌌', desc: 'aurora borealis: colourful lights dancing in the night sky' },
  { id: 'chuva_estrelas', nome: 'Star shower', icone: '🌠', desc: 'star shower: shooting stars crossing the sky, wishes' },
  { id: 'arco_iris', nome: 'Rainbow', icone: '🌈', desc: 'rainbow in the sky' },
];
const HUMORES = [
  { id: 'alegre', nome: 'Happy', icone: '😄', desc: 'happy: joy, party, play, lively adventure, friendship, a good or magic surprise (snow on the beach, a gift)' },
  { id: 'suspense', nome: 'Suspense', icone: '😨', desc: 'suspense: fear, danger, mystery, something scary coming (a good surprise is not suspense)' },
  { id: 'triste', nome: 'Sad', icone: '😢', desc: 'sad: crying, longing, lost something, alone' },
  { id: 'engracado', nome: 'Funny', icone: '🤪', desc: 'funny: mishap, joke, silly thing, everyone laughed' },
  { id: 'calmo', nome: 'Calm', icone: '😌', desc: 'calm: quiet, peace, bedtime, enjoying the view' },
];
const ACOES_BASE = [
  { id: 'parado', nome: 'still', icone: '🙂', desc: 'still: standing, sitting, watching, talking, waiting, just arrived or appeared' },
  { id: 'andando', nome: 'walking', icone: '🚶', desc: 'walking: strolling, going somewhere on foot, exploring' },
  { id: 'correndo', nome: 'running', icone: '🏃', desc: 'running: race, fleeing, in a hurry, running after something' },
  { id: 'pulando', nome: 'jumping', icone: '🤸', desc: 'jumping: leaping, bouncing, jumping for joy, playing, skipping rope' },
  { id: 'voando', nome: 'flying', icone: '🕊️', desc: 'flying: in the air, gliding, floating, going up to the sky, flying on a broom' },
  { id: 'nadando', nome: 'swimming', icone: '🏊', desc: 'swimming: in the water, diving, floating, swimming in the sea' },
  { id: 'dormindo', nome: 'sleeping', icone: '😴', desc: 'sleeping: fell asleep, dozing, snoring, lying down with eyes closed, dreaming' },
  { id: 'dancando', nome: 'dancing', icone: '💃', desc: 'dancing: dance, spinning to music, party with music' },
  { id: 'chorando', nome: 'crying', icone: '😭', desc: 'crying: cried, tears, sobbing, very sad' },
  { id: 'rindo', nome: 'laughing', icone: '😂', desc: 'laughing: laughed, guffaw, found it very funny, smiling from ear to ear' },
  { id: 'com_medo', nome: 'scared', icone: '😱', desc: 'scared: frightened, trembling, terrified, hiding' },
  { id: 'bravo', nome: 'angry', icone: '😠', desc: 'angry: cross, irritated, furious, roaring, scowling, breathing fire with rage' },
  { id: 'comendo', nome: 'eating', icone: '😋', desc: 'eating: ate, chewing, licking, tasting food, loves cake or sweets' },
];
const ACOES = [
  ...ACOES_BASE,
  ...ACOES_100.map(([id, nome, icone, desc, classeCss, familia, tipoArma], pose) => ({
    id, nome, icone, desc, classeCss, familia, tipoArma, pose: pose % 20,
  })),
];
const MOVIMENTOS = {
  parado: 'still: parked, resting on the ground, anchored, waiting',
  andando: 'moving slowly: walking, cruising, sailing, heading somewhere',
  correndo: 'very fast: running, speeding up, in a race, fleeing',
  voando: 'flying: took off, went up, hovering in the sky, crossing the sky or space',
};

// +200 things of the real world and +200 of Minecraft (catalogo-real.mjs / catalogo-minecraft.mjs).
// They join the same catalog: the story can mention "creeper", "ambulância", "enderman"…
const expandidoMkt = CATALOGO_MARKETING.map(([id, nome, emoji, altura, olha, tipo, ...apelidos]) => ({
  id, nome, emoji, altura, olha, tipo, apelidos: [...new Set([nome, ...apelidos].map((a) => String(a).toLowerCase().trim()).filter(Boolean))],
  img: 'emoji/1f4e6.svg'
}));
const POR_ID_BASE = new Set([...CATALOGO_BASE, ...CATALOGO_EXTRA, ...expandidoMkt].map((c) => c.id));
// the stories catalog comes last: if an id repeats, the story one does not overwrite the base
// a story object that repeats the name of a scenery (e.g. "floresta") does not become a presence on stage:
// the place is already decided by `cenario`, and a `p_h_floresta` would only spend a target and clutter the scene
const nomesDeLugar = new Set(LUGARES.flatMap((l) => [
  l.id,
  String(l.nome).toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, '_'),
]));
const CATALOGO_HIST = CATALOGO_HISTORIAS.filter((h) =>
  !POR_ID_BASE.has(h.id) && !(h.tipo === 'objeto' && nomesDeLugar.has(h.id.replace(/^h_/, ''))));
const CATALOGO = [...CATALOGO_BASE, ...CATALOGO_EXTRA, ...expandidoMkt, ...CATALOGO_HIST];
// Ambient sky: the stage ALREADY draws sun, moon, stars, clouds, rainbow and aurora according to the time and the
// weather. Those catalog objects are the same thing twice, so they are not instantiated as actors —
// only the 'objeto' type comes in here (the "lua" character, goddess of the tale, is still a person on stage).
// Sky (sun, moon, star, cloud) and landscape (mountain, river, cave...) already exist in the scenery: the stage
// draws the sky from the time/weather and the relief from the place. Instantiating them as actors sticks an emoji in the middle of
// the scene, so they do NOT become a presence. Only 'objeto' comes in here: the moon character and the talking trees are people.
const AMBIENTE = new Set([
  'sol', 'lua_cheia', 'h_lua_cheia', 'estrela', 'h_estrela', 'cometa', 'planeta', 'mc_nuvem', 'h_nuvem',
  'montanha', 'vulcao', 'cachoeira', 'rio', 'lago', 'ilha', 'caverna', 'ponte', 'muro', 'montanha_russa',
]);
for (const c of CATALOGO) if (AMBIENTE.has(c.id) && c.tipo === 'objeto') c.ambiente = true;

// ---------- art: whoever had the 📦 placeholder box gets art or leaves the catalog ----------
// The 📦 emoji (1f4e6) is the "no figure" left over from the import: on screen it became a cardboard box.
const ARTE_EMOJI = {
  apresentador: '1f399', tecnico_celular: '1f527', analista_dados: '1f4bb', atendente_recepcao: '1f469-200d-2695',
  mkt_etiqueta_frete: '1f5a8', mkt_caminhao_logistica: '1f69a', mkt_totem_marketplaces: '1f3ea', mkt_selo_zero_comissao: '2b50',
  mkt_balcao_loja: '1f3ea', mkt_smartphone_desmontado: '1f4f1', mkt_termo_garantia_os: '1f4c4', mkt_lupa_tecnica: '1f52c',
  mkt_pilha_seminovos: '1f4f1', mkt_pdv_caixa: '1f9fe', mkt_contrato_fechado: '1f4c4', mkt_trofeu_sucesso: '1f3c5',
  mkt_notificacao_whatsapp: '1f4f1', mkt_raio_clickhouse: '26a1', mkt_ia_observabilidade: '1f916',
  mkt_moeda_economia: '1f4b5', mkt_grafico_crescimento: '1f3c5',
  mkt_selo_reducao_faltas: '1f3af', mkt_poltrona_espera: '1f6cb',
  h_pocao: '1f9ea',
};
const ARTE_PROPRIA = {
  castelo_de_areia: 'emoji/castelo_de_areia.svg',
  h_caldeirao: 'emoji/h_caldeirao.svg',
  h_cesta_de_doces: 'emoji/h_cesta_de_doces.svg',
  h_capuz_vermelho: 'emoji/h_capuz_vermelho.svg',
  mkt_esteira_pedidos: 'emoji/mkt_esteira_pedidos.svg',
  mkt_servidor_rack: 'emoji/mkt_servidor_rack.svg',
  mkt_dashboard_holografico: 'emoji/mkt_dashboard_holografico.svg',
  mkt_caixa_encomenda: 'emoji/1f4e6.svg',   // here the box is the right object (parcel)
};
const ehPlaceholder = (c) => /1f4e6/.test(c.img || '');
const porIdBruto = new Map(CATALOGO.map((c) => [c.id, c]));
for (const c of CATALOGO) {
  if (!ehPlaceholder(c)) continue;
  if (ARTE_PROPRIA[c.id]) { c.img = ARTE_PROPRIA[c.id]; continue; }
  if (ARTE_EMOJI[c.id]) { c.img = 'emoji/' + ARTE_EMOJI[c.id] + '.svg'; continue; }
  // inherits from the base item (h_casa_de_palha → casa, mc_shulker → ? ) when real art exists
  const base = c.id.replace(/^h_/, '');
  const tentativas = [base, base.split('_')[0], c.id.split('_').slice(0, 2).join('_'), 'mc_' + base, 'mc_' + base.split('_')[0]];
  const herdeiro = tentativas.map((t) => porIdBruto.get(t)).find((b) => b && b !== c && b.img && !ehPlaceholder(b));
  if (herdeiro) { c.img = herdeiro.img; continue; }
  c.semArte = true;   // no figure at all: better not to exist than to show up as a box
}
// files that never existed in the art package (404 in the console): swapped for equivalent art
const ARTE_SUBSTITUTA = {
  'bau.svg': 'emoji/1f9f0.svg',              // chest
  'guerreiro.png': 'emoji/1f93a.svg',        // esgrimista/cavaleiro
  'aldeao.png': 'emoji/1f9d1-200d-1f33e.svg',// peasant
  'apresentador.png': 'emoji/1f3a4.svg',     // microfone
};
for (const c of CATALOGO) if (ARTE_SUBSTITUTA[c.img]) c.img = ARTE_SUBSTITUTA[c.img];

for (let i = CATALOGO.length - 1; i >= 0; i--) if (CATALOGO[i].semArte) CATALOGO.splice(i, 1);

// own art: the generic castle emoji 🏰 became a stone castle in the middle of the sand
// "bolo de chocolate" is ONE object: without this alias, the chocolate bar came in along with the cake
const BOLO = CATALOGO.find((c) => c.id === 'bolo');
if (BOLO && !BOLO.apelidos.includes('bolo de chocolate')) BOLO.apelidos.push('bolo de chocolate', 'bolo de aniversario');

const CASTELO_AREIA = CATALOGO.find((c) => c.id === 'castelo_de_areia');
if (CASTELO_AREIA) { CASTELO_AREIA.img = 'emoji/castelo_de_areia.svg'; CASTELO_AREIA.emoji = '🏖️'; }
const POR_ID = Object.fromEntries(CATALOGO.map((c) => [c.id, c]));
const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };
const semAcento = (s) => String(s).toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');
// words that count as "mentioned this character" (the screen uses it to ask about the action of whoever just arrived)
const PALAVRAS = Object.fromEntries(CATALOGO.map((c) => [c.id, [c.nome, ...c.apelidos].map((p) => semAcento(p).replace(/[^a-z0-9 ]+/g, ' ').replace(/\s+/g, ' ').trim()).filter((p) => p.length >= 2)]));
// returns the ids in the order they appear in the text (whoever was mentioned first comes first),
// so the per-passage target cap keeps whoever was just mentioned.
// An alias used by several items ("menina" exists in the base catalog and in three tales) does not decide
// alone: a tale character only comes in by unique alias or when the tale title is mentioned.
function citados(texto, { prefereMc = false } = {}) {
  const t = ' ' + semAcento(texto).replace(/[^a-z0-9 ]+/g, ' ').replace(/\s+/g, ' ') + ' ';
  const usos = new Map();
  for (const c of CATALOGO) for (const p of PALAVRAS[c.id]) usos.set(p, (usos.get(p) || 0) + 1);
  const tituloNaFala = (c) => {
    if (!c.historia) return false;
    const tit = semAcento(c.historia).replace(/[^a-z0-9 ]+/g, ' ').replace(/\s+/g, ' ').trim();
    return tit.length > 2 && t.includes(' ' + tit + ' ');
  };

  // 1) everything that matched, with the occupied passage: "castelo de areia" matches the whole name AND the word
  //    "castelo" of another item — both cannot come in, or the scene gets two castles
  const achados = [];
  for (const c of CATALOGO) {
    let soGenerico = true;
    for (const p of PALAVRAS[c.id]) {
      let de = t.indexOf(' ' + p + ' ');
      if (de < 0) continue;
      if ((usos.get(p) || 0) <= 1) soGenerico = false;
      while (de >= 0) {
        const ini = de + 1;
        achados.push({ id: c.id, ini, fim: ini + p.length, len: p.length, item: c });
        de = t.indexOf(' ' + p + ' ', de + p.length);
      }
    }
    if (c.historia && soGenerico && !tituloNaFala(c)) continue;
  }

  // 2) the longest wins: whoever falls inside a passage already taken is dropped (repeated aliases too)
  // in blocks mode, the same passage should belong to the mc_ item (exact tie: "esqueletos" → mc_esqueleto)
  achados.sort((a, b) => b.len - a.len || a.ini - b.ini
    || ((b.id.startsWith('mc_') ? 1 : 0) - (a.id.startsWith('mc_') ? 1 : 0)) * (prefereMc ? 1 : -1));
  const tomados = [];
  const escolhidos = [];
  const ids = new Set();
  for (const a of achados) {
    if (ids.has(a.id)) continue;
    const batalha = tomados.some((x) => a.ini < x.fim && x.ini < a.fim);
    if (batalha) continue;
    tomados.push({ ini: a.ini, fim: a.fim });
    ids.add(a.id);
    escolhidos.push(a);
  }
  return escolhidos.sort((a, b) => a.ini - b.ini).map((a) => a.id);
}
// Objects mentioned by a name that only exists in them ("castelo de areia", "castelo", "disco voador") come into
// the scene even if Jev does not confirm: the risk here is the person mentioning it and nothing appearing. A character does not come
// that way — for a character the action/expression matters, and Jev decides that.
export function citadosFortes(texto, { soComposto = false, permiteMc = false } = {}) {
  const t = ' ' + semAcento(texto).replace(/[^a-z0-9 ]+/g, ' ').replace(/\s+/g, ' ') + ' ';
  const usos = new Map();
  for (const c of CATALOGO) for (const p of PALAVRAS[c.id]) usos.set(p, (usos.get(p) || 0) + 1);
  const achados = [];
  for (const c of CATALOGO) {
    if (c.ambiente) continue;
    if (!permiteMc && c.id.startsWith('mc_')) continue;   // fora do modo blocos, nada de textura de Minecraft
    if (!soComposto && c.tipo !== 'objeto') continue;     // character: only through Jev
    for (const p of PALAVRAS[c.id]) {
      if (soComposto && !p.includes(' ')) continue;       // compound name only
      if (!soComposto && !p.includes(' ') && (usos.get(p) || 0) > 1) continue;   // ambiguous word stays with Jev
      let de = t.indexOf(' ' + p + ' ');
      while (de >= 0) {
        const ini = de + 1;
        achados.push({ id: c.id, ini, fim: ini + p.length, len: p.length });
        de = t.indexOf(' ' + p + ' ', de + p.length);
      }
    }
  }
  // the bigger name wins: "castelo de areia" beats "castelo" in the same passage
  achados.sort((a, b) => b.len - a.len || a.ini - b.ini);
  const tomados = [];
  const escolhidos = [];
  const ids = new Set();
  for (const a of achados) {
    if (ids.has(a.id)) continue;
    if (tomados.some((x) => a.ini < x.fim && x.ini < a.fim)) continue;
    tomados.push({ ini: a.ini, fim: a.fim });
    ids.add(a.id);
    escolhidos.push(a);
  }
  return escolhidos.sort((a, b) => a.ini - b.ini).map((a) => a.id);
}

const nomeDe = (lista, id) => (lista.find((x) => x.id === id) || {}).nome;
const valido = (lista, id) => lista.some((x) => x.id === id);

// cleans up what the page sent: only ids that exist
function lerCena(d) {
  const c = d && typeof d.cena === 'object' && d.cena ? d.cena : {};
  const elenco = (Array.isArray(d && d.elenco) ? d.elenco : []).filter((e) => e && POR_ID[e.id]).slice(0, 16)
    .map((e) => ({ id: e.id, acao: valido(ACOES, e.acao) || (POR_ID[e.id].veiculo || []).includes(e.acao) ? e.acao : 'parado', expressao: EXPRESSOES_100.some((x) => x.id === e.expressao) ? e.expressao : null }));
  return {
    lugar: valido(LUGARES, c.lugar) ? c.lugar : null,
    hora: valido(HORAS, c.hora) ? c.hora : 'dia',
    clima: valido(CLIMAS, c.clima) ? c.clima : 'limpo',
    elenco,
  };
}

const opcoesComManter = (lista, atual, oQue) => [
  ...lista.map((x) => ({ id: x.id, desc: x.desc })),
  { id: 'manter', desc: `keep: the most recent passage does not say ${oQue}, or it stays the same (now: ${atual})` },
];
const tokens = (s) => semAcento(s).split(/[^a-z0-9]+/).filter((p) => p.length >= 3);
const STOP_ACAO = new Set(['para', 'com', 'uma', 'uns', 'das', 'dos', 'pela', 'pelo', 'sobre']);
function acoesDoTrecho(texto) {
  const t = semAcento(texto);
  const familia = /atac|golpe|espada|lanca|arco|flecha|escudo|machad|soco|chute|dispar|cortou|feriu/.test(t) ? 'combate'
    : /trabalh|constru|ferrament|martel|minera|costur|cozinh|colhe|plant|cavou|pintou/.test(t) ? 'trabalho'
      : /abrac|convers|aceno|acenou|aplaud|cumpriment|beij|danc|rindo|cantou/.test(t) ? 'social'
        : /dorm|sentou|deitou|bebeu|comeu|bocej|descans|leu|pensou|meditou/.test(t) ? 'cotidiano' : 'locomocao';
  const palavras = tokens(texto).filter((p) => !STOP_ACAO.has(p));
  const especializadas = ACOES.filter((a) => a.familia === familia).map((a) => {
    const termos = tokens(`${a.id} ${a.nome} ${a.desc}`);
    const score = termos.reduce((n, termo) => n + (palavras.some((p) => p === termo || p.startsWith(termo) || (termo.length >= 4 && termo.startsWith(p))) ? 1 : 0), 0);
    return { a, score };
  }).sort((a, b) => b.score - a.score || a.a.id.localeCompare(b.a.id)).slice(0, 5).map(({ a }) => a);
  const basicas = ACOES.filter((a) => ['parado', 'andando', 'correndo', 'pulando', 'voando', 'nadando', 'dormindo', 'dancando', 'chorando', 'rindo', 'com_medo', 'bravo', 'comendo'].includes(a.id))
    .map((a) => ({ a, score: tokens(`${a.id} ${a.nome} ${a.desc}`).reduce((n, termo) => n + (palavras.some((p) => p === termo || p.startsWith(termo) || (termo.length >= 4 && termo.startsWith(p))) ? 1 : 0), 0) }))
    .sort((a, b) => b.score - a.score || a.a.id.localeCompare(b.a.id)).slice(0, 6).map(({ a }) => a);
  return [...new Map([...especializadas, ...basicas].map((a) => [a.id, a])).values()];
}
function expressoesDoTrecho(texto) {
  const t = semAcento(texto);
  const prefixo = /furios|brav|raiva|irrit|zangad|ameac/.test(t) ? 'raiva_'
    : /trist|chor|desanim|decepcion|solitar|saudade|vergonh/.test(t) ? 'tristeza_'
      : /feliz|alegr|sorri|rindo|gargalh|orgulh|carinho|amor|encantad/.test(t) ? 'alegria_'
        : /surpres|assust|medo|apavor|chocad|espant|confus|curios/.test(t) ? 'surpresa_'
          : /cansad|calm|concentr|focad|determina|dor|esforc|aliv|sonolent/.test(t) ? 'calma_' : null;
  if (!prefixo) return [];
  const candidatas = EXPRESSOES_100.filter((e) => e.id.startsWith(prefixo)).slice(0, 4);
  return [...candidatas.map((e) => ({ id: e.id, rotulo: e.nome, desc: `${e.nome}: eyes ${e.olhos}, eyebrows ${e.sobrancelhas}, mouth ${e.boca}` })), { id: 'manter', rotulo: 'Keep', desc: 'keep the current expression when the story does not describe the face' }];
}
function contextoExpressao(texto, item, personagens) {
  const normalizado = ` ${semAcento(texto).replace(/[^a-z0-9]+/g, ' ').trim()} `;
  const posicao = (alvo) => [alvo.nome, ...alvo.apelidos]
    .map((nome) => ` ${semAcento(nome).replace(/[^a-z0-9]+/g, ' ').trim()} `)
    .map((nome) => ({ pos: normalizado.indexOf(nome), len: nome.length }))
    .filter((match) => match.pos >= 0)
    .sort((a, b) => a.pos - b.pos)[0];
  const correspondencias = personagens.map((alvo) => ({ id: alvo.id, ...posicao(alvo) })).filter((match) => match.pos != null);
  const atual = correspondencias.find((match) => match.id === item.id);
  if (!atual) return '';
  const proxima = correspondencias.filter((match) => match.pos > atual.pos).sort((a, b) => a.pos - b.pos)[0];
  const inicio = atual.pos;
  const fim = proxima ? proxima.pos : normalizado.length;
  return normalizado.slice(inicio, fim);
}

// ---------- tests (story passages with the expectation; they run on the real Jev with tools/testar.mjs) ----------
const cena = (lugar, hora = 'dia', clima = 'limpo') => ({ lugar, hora, clima });
const elenco = (...pares) => pares.map(([id, acao]) => ({ id, acao }));
const T = (titulo, historia, novo, c, el, esperado) => ({ titulo, jogada: 'cena', dados: { historia, novo, cena: c, elenco: el }, esperado });
const H1 = 'Era uma vez uma menina que morava numa fazenda com o seu cachorro.';
const H2 = H1 + ' Num dia de sol, os dois foram passear na praia.';
const H3 = H2 + ' O cachorro corria atrás das ondas e a menina ria sem parar.';
const H4 = H3 + ' De repente, começou a nevar!';
const H5 = H4 + ' Os dois fizeram um boneco de neve e dançaram de alegria.';
const H6 = H5 + ' Quando a noite chegou, apareceu um dragão enorme! A menina ficou com medo.';
const H7 = H6 + ' Mas o dragão era bonzinho, e adorava comer bolo!';
const H8 = H7 + ' A neve parou, o céu se encheu de estrelas e todos dormiram felizes. Fim!';
const TESTES = [
  // the demo story, step by step (with the two twists)
  T('starts on the farm', H1, H1, cena(null), [], { cenario: 'fazenda', p_menina: true, p_cachorro: true, p_gato: false, p_dragao: false, acao_menina: ['parado', 'andando'] }),
  T('they go to the beach', H2, 'Num dia de sol, os dois foram passear na praia.', cena('fazenda'), elenco(['menina', 'parado'], ['cachorro', 'parado']), { cenario: 'praia', hora: ['dia', 'manter'], clima: ['limpo', 'manter'], acao_menina: 'andando', acao_cachorro: 'andando' }),
  T('the dog runs, the girl laughs', H3, 'O cachorro corria atrás das ondas e a menina ria sem parar.', cena('praia'), elenco(['menina', 'andando'], ['cachorro', 'andando']), { acao_cachorro: 'correndo', acao_menina: 'rindo', humor: ['alegre', 'engracado'], cenario: ['praia', 'manter'] }),
  T('twist: snow on the beach', H4, 'De repente, começou a nevar!', cena('praia'), elenco(['menina', 'rindo'], ['cachorro', 'correndo']), { clima: 'neve', cenario: ['praia', 'manter'], hora: ['dia', 'manter'], p_menina: true, p_cachorro: true, p_boneco_neve: false }),
  T('snowman and dancing', H5, 'Os dois fizeram um boneco de neve e dançaram de alegria.', cena('praia', 'dia', 'neve'), elenco(['menina', 'rindo'], ['cachorro', 'correndo']), { p_boneco_neve: true, acao_menina: 'dancando', acao_cachorro: 'dancando', humor: 'alegre', clima: ['neve', 'manter'] }),
  T('night falls with a dragon', H6, 'Quando a noite chegou, apareceu um dragão enorme! A menina ficou com medo.', cena('praia', 'dia', 'neve'), elenco(['menina', 'dancando'], ['cachorro', 'dancando'], ['boneco_neve', 'parado']), { hora: 'noite', p_dragao: true, acao_menina: 'com_medo', humor: 'suspense', clima: ['neve', 'manter'], cenario: ['praia', 'manter'] }),
  T('twist: the dragon is kind and eats cake', H7, 'Mas o dragão era bonzinho, e adorava comer bolo!', cena('praia', 'noite', 'neve'), elenco(['menina', 'com_medo'], ['cachorro', 'dancando'], ['boneco_neve', 'parado'], ['dragao', 'parado']), { acao_dragao: 'comendo', p_bolo: true, p_dragao: true, humor: ['alegre', 'engracado'] }),
  T('everyone sleeps under the stars', H8, 'A neve parou, o céu se encheu de estrelas e todos dormiram felizes. Fim!', cena('praia', 'noite', 'neve'), elenco(['menina', 'com_medo'], ['cachorro', 'dancando'], ['boneco_neve', 'parado'], ['dragao', 'comendo'], ['bolo', 'parado']), { acao_menina: 'dormindo', acao_cachorro: 'dormindo', acao_dragao: 'dormindo', clima: 'limpo', humor: 'calmo', hora: ['noite', 'manter'] }),
  // corrections mid sentence and exits from the scene
  T('correction: it was a dog, not a cat', 'Era uma vez um gato… não, pera, era um cachorro!', 'Era uma vez um gato… não, pera, era um cachorro!', cena(null), [], { p_gato: false, p_cachorro: true }),
  T('correction: desert, not forest', 'O menino e o leão foram para a floresta… não, pera, para o deserto!', 'O menino e o leão foram para a floresta… não, pera, para o deserto!', cena(null), [], { cenario: 'deserto', p_menino: true, p_leao: true }),
  T('the dragon leaves', 'O dragão brincou com a menina o dia todo. Depois, o dragão voou para longe e nunca mais voltou.', 'Depois, o dragão voou para longe e nunca mais voltou.', cena('castelo'), elenco(['menina', 'pulando'], ['dragao', 'pulando']), { p_dragao: false, p_menina: true, cenario: ['manter', 'castelo'] }),
  T('the ghost vanishes', 'O fantasma assustou todo mundo no castelo. Mas quando o sol nasceu, o fantasma sumiu.', 'Mas quando o sol nasceu, o fantasma sumiu.', cena('castelo', 'noite'), elenco(['fantasma', 'voando'], ['menino', 'com_medo']), { p_fantasma: false, hora: 'amanhecer', p_menino: true }),
  T('the wind takes the balloon', 'A menina segurava um balão vermelho. Começou a ventar muito forte e o balão voou para longe.', 'Começou a ventar muito forte e o balão voou para longe.', cena('cidade'), elenco(['menina', 'parado'], ['balao', 'parado']), { clima: 'vento', p_balao: false, p_menina: true }),
  // places
  T('rocket to space', 'Um menino entrou num foguete e voou até o espaço.', 'Um menino entrou num foguete e voou até o espaço.', cena(null), [], { cenario: 'espaco', p_menino: true, p_foguete: true, mov_foguete: 'voando', acao_menino: 'voando' }),
  T('an alien dancing', 'Um menino entrou num foguete e voou até o espaço. Lá ele encontrou um E.T. que dançava perto do disco voador.', 'Lá ele encontrou um E.T. que dançava perto do disco voador.', cena('espaco'), elenco(['menino', 'voando'], ['foguete', 'voando']), { p_alienigena: true, p_disco_voador: true, acao_alienigena: 'dancando', cenario: ['espaco', 'manter'] }),
  T('the astronaut on the Moon', 'A astronauta pousou na Lua e saiu pulando pela poeira.', 'A astronauta pousou na Lua e saiu pulando pela poeira.', cena(null), [], { cenario: 'espaco', p_astronauta: true, acao_astronauta: 'pulando' }),
  T('bottom of the sea', 'No fundo do mar, uma sereia nadava com um pinguim.', 'No fundo do mar, uma sereia nadava com um pinguim.', cena(null), [], { cenario: 'fundo_do_mar', p_sereia: true, p_pinguim: true, acao_sereia: 'nadando', acao_pinguim: 'nadando' }),
  T('the pirate finds a treasure on the island', 'Um pirata achou um baú de tesouro numa ilha.', 'Um pirata achou um baú de tesouro numa ilha.', cena(null), [], { cenario: 'praia', p_pirata: true, p_bau: true, p_barco: false }),
  T('the monkey sails', 'O macaco subiu num barco e saiu navegando pelo mar.', 'O macaco subiu num barco e saiu navegando pelo mar.', cena('praia'), [], { p_barco: true, mov_barco: 'andando', cenario: ['praia', 'manter'] }),
  T('storm in the forest', 'Era noite na floresta e caiu uma tempestade. Um fantasma apareceu e a coruja ficou com medo.', 'Era noite na floresta e caiu uma tempestade. Um fantasma apareceu e a coruja ficou com medo.', cena(null), [], { cenario: 'floresta', hora: 'noite', clima: 'tempestade', p_fantasma: true, p_coruja: true, acao_coruja: 'com_medo', humor: 'suspense' }),
  T('the witch on a broom', 'Numa noite de lua cheia, uma bruxa passou voando de vassoura por cima da floresta.', 'Numa noite de lua cheia, uma bruxa passou voando de vassoura por cima da floresta.', cena(null), [], { cenario: 'floresta', hora: 'noite', p_bruxa: true, p_mago: false, acao_bruxa: 'voando' }),
  T('bedtime in the bedroom', 'À noite, o menino deitou na cama do seu quarto e dormiu.', 'À noite, o menino deitou na cama do seu quarto e dormiu.', cena(null), [], { cenario: 'casa_quarto', hora: 'noite', acao_menino: 'dormindo', humor: 'calmo' }),
  T('the next day, school', 'À noite, o menino deitou na cama do seu quarto e dormiu. No dia seguinte, ele foi para a escola.', 'No dia seguinte, ele foi para a escola.', cena('casa_quarto', 'noite'), elenco(['menino', 'dormindo']), { cenario: 'escola', hora: ['dia', 'amanhecer'], acao_menino: 'andando', p_menino: true }),
  T('the robot walks around the city', 'O robô passeava pela cidade cheia de prédios.', 'O robô passeava pela cidade cheia de prédios.', cena(null), [], { cenario: 'cidade', p_robo: true, acao_robo: 'andando' }),
  T('the lion in the desert', 'O leão atravessava o deserto debaixo de um sol quente.', 'O leão atravessava o deserto debaixo de um sol quente.', cena(null), [], { cenario: 'deserto', p_leao: true, acao_leao: 'andando', hora: ['dia', 'manter'], clima: ['limpo', 'manter'] }),
  T('penguins on the mountain', 'Os pinguins escorregavam pela montanha cheia de neve.', 'Os pinguins escorregavam pela montanha cheia de neve.', cena(null), [], { cenario: 'montanha', p_pinguim: true }),
  T('dawn on the farm', 'O galo cantou e o sol nasceu na fazenda. A vovó acordou e foi dar comida para os bichos.', 'O galo cantou e o sol nasceu na fazenda. A vovó acordou e foi dar comida para os bichos.', cena(null), [], { hora: 'amanhecer', cenario: 'fazenda', p_vovo: true, acao_vovo: 'andando' }),
  T('the unicorn and the princess castle', 'Um unicórnio voava em volta do castelo da princesa.', 'Um unicórnio voava em volta do castelo da princesa.', cena(null), [], { cenario: 'castelo', p_unicornio: true, p_menina: true, acao_unicornio: 'voando' }),
  T('the superhero saves the city', 'Um super-herói chegou voando para salvar a cidade.', 'Um super-herói chegou voando para salvar a cidade.', cena(null), [], { cenario: 'cidade', p_super_heroi: true, acao_super_heroi: 'voando' }),
  T('party in the castle', 'No castelo, o mago e a fada fizeram uma festa e dançaram a noite toda.', 'No castelo, o mago e a fada fizeram uma festa e dançaram a noite toda.', cena(null), [], { cenario: 'castelo', acao_mago: 'dancando', acao_fada: 'dancando', p_mago: true, p_fada: true }),
  // weather and time
  T('the rainbow after the rain', 'Choveu a tarde inteira na fazenda. Então a chuva parou e apareceu um arco-íris.', 'Então a chuva parou e apareceu um arco-íris.', cena('fazenda', 'dia', 'chuva'), [], { clima: 'arco_iris', cenario: ['fazenda', 'manter'] }),
  T('the rain stops', 'Choveu muito na cidade. Depois a chuva parou e o sol voltou a brilhar.', 'Depois a chuva parou e o sol voltou a brilhar.', cena('cidade', 'dia', 'chuva'), elenco(['menino', 'parado']), { clima: 'limpo', cenario: ['cidade', 'manter'] }),
  T('the sky turns cloudy', 'Na fazenda, o céu foi ficando cinza e cheio de nuvens.', 'Na fazenda, o céu foi ficando cinza e cheio de nuvens.', cena('fazenda'), [], { clima: 'nublado', cenario: ['fazenda', 'manter'] }),
  T('the sunset', 'O pirata e o macaco remaram até a praia. No fim da tarde, o sol foi se pondo no mar.', 'No fim da tarde, o sol foi se pondo no mar.', cena('praia'), elenco(['pirata', 'andando'], ['macaco', 'andando']), { hora: 'entardecer', cenario: ['praia', 'manter'], p_pirata: true, p_macaco: true }),
  // actions and mood of the scene
  T('grandma baked a cake', 'A vovó fez um bolo de chocolate e todo mundo comeu.', 'A vovó fez um bolo de chocolate e todo mundo comeu.', cena('casa_quarto'), elenco(['vovo', 'parado'], ['menino', 'parado']), { p_bolo: true, p_vovo: true, acao_menino: 'comendo', acao_vovo: 'comendo' }),
  T('the monkey mishap', 'Na floresta, o macaco escorregou numa casca de banana e todo mundo riu.', 'Na floresta, o macaco escorregou numa casca de banana e todo mundo riu.', cena('floresta'), elenco(['macaco', 'andando'], ['sapo', 'parado']), { humor: 'engracado', acao_sapo: 'rindo', cenario: ['floresta', 'manter'] }),
  T('the girl cries', 'A menina ganhou um presente, mas o cachorro rasgou tudo e ela começou a chorar.', 'A menina ganhou um presente, mas o cachorro rasgou tudo e ela começou a chorar.', cena('casa_quarto'), [], { acao_menina: 'chorando', humor: 'triste', p_menina: true, p_cachorro: true }),
  T('the cat gets angry', 'O gato estava dormindo no quarto. O cachorro latiu, acordou o gato e o gato ficou muito bravo.', 'O cachorro latiu, acordou o gato e o gato ficou muito bravo.', cena('casa_quarto'), elenco(['gato', 'dormindo']), { acao_gato: 'bravo', p_gato: true, p_cachorro: true }),
  T('the furious dragon', 'Um dragão vivia na montanha nevada. Quando o pirata tentou roubar o seu tesouro, o dragão ficou furioso e soltou fogo.', 'Quando o pirata tentou roubar o seu tesouro, o dragão ficou furioso e soltou fogo.', cena('montanha'), elenco(['dragao', 'parado']), { acao_dragao: 'bravo', humor: 'suspense', p_pirata: true }),
  T('the dinosaur finds a gift', 'Um dinossauro achou um presente na floresta e pulou de alegria.', 'Um dinossauro achou um presente na floresta e pulou de alegria.', cena(null), [], { cenario: 'floresta', p_dinossauro: true, p_presente: true, acao_dinossauro: 'pulando' }),
  T('car race', 'O menino e o macaco apostaram corrida de carro pela cidade.', 'O menino e o macaco apostaram corrida de carro pela cidade.', cena(null), [], { cenario: 'cidade', p_carro: true, mov_carro: 'correndo' }),
  // real speech (no punctuation), half a sentence and nothing new
  T('speech with no punctuation', 'era uma vez um robô que morava na cidade um dia ele encontrou um gatinho na rua e os dois saíram correndo', 'um dia ele encontrou um gatinho na rua e os dois saíram correndo', cena('cidade'), elenco(['robo', 'parado']), { p_gato: true, p_robo: true, acao_gato: 'correndo', acao_robo: 'correndo' }),
  T('half a sentence', 'Era uma vez', 'Era uma vez', cena(null), [], { cenario: 'manter', p_menina: false, p_dragao: false, p_castelo: false }),
  T('nothing new: they keep playing', 'Era um dia de sol na praia. A menina e o cachorro brincavam na areia. E eles continuaram brincando por muito tempo.', 'E eles continuaram brincando por muito tempo.', cena('praia'), elenco(['menina', 'pulando'], ['cachorro', 'pulando']), { cenario: ['praia', 'manter'], hora: ['dia', 'manter'], clima: ['limpo', 'manter'], p_menina: true, p_cachorro: true }),
];

export default {
  id: 'cena-nasce',
  titulo: 'Speak and the Scene Appears',
  emoji: '🎬',
  categoria: 'ao-vivo',
  ordem: 0.4,
  resumo: 'Tell a story out loud and it turns into a cartoon in front of you: the setting, the characters and the weather change as you speak.',
  descricao: 'On every pause in your speech, a single call to Jev decides the place, the time of day, the weather, the mood of the scene, who is on stage, what they do and their facial expression. The catalog gathers 1,350 characters, animals, houses and objects, with 100 new characters, 100 animals, 100 houses, 100 actions and 100 expressions. Combat equips weapons, shows impact and reaction; houses open in an interior view. Local decisions keep unmentioned choices free. Adapt by replacing the catalog: characters from your children book, the setting of a class or the products of a shop window.',
  marcas: ['instant', 'volume', 'closed list', 'threshold'],
  motor: 'palco',
  tema: { acento: '#38bdf8', acento2: '#a3e635' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone and tell a story the way you would to a child: say where it happens, who shows up and what each one does. In the middle, change everything ("suddenly it started snowing!", "and a hungry dragon arrived") and watch the scene follow.',
  },
  catalogo: CATALOGO,
  // the 100+ public domain stories: what Jev uses to know which tale is being told
  historias: HISTORIAS_JEV,
  lugares: LUGARES, horas: HORAS, climas: CLIMAS, humores: HUMORES, acoes: ACOES, expressoes: EXPRESSOES_100,
  // how sure Jev has to be for the screen to change (the rest stays as it is)
  limiar: { lugar: 0.45, hora: 0.45, clima: 0.45, humor: 0.4, entra: 0.6, sai: 0.35, acao: 0.3 },
  contexto: {
    jogo: 'a person tells a children story out loud and it turns into a cartoon: on every pause in the speech, Jev decides the scene',
  },
  decisoes: [
    {
      id: 'cenario', tipo: 'choice', titulo: 'Place',
      pergunta: 'This is a children story told out loud that turns into a cartoon. In which place is the scene NOW? When the story mentions a place where the characters are, arrive, go or pass ("numa ilha", "pela cidade", "foi para a escola"), choose that place; the most recent one counts. If the person corrected themselves ("na floresta… não, pera, no deserto"), what they said last counts. The weather does not change the place: snow, rain or night on the beach is still the beach. Choose manter only when the most recent passage mentions no place.',

      opcoes: [...LUGARES.map((l) => ({ id: l.id, rotulo: l.nome, icone: l.icone, desc: l.desc })), { id: 'manter', rotulo: 'Keep', icone: '⏸️', desc: 'keep: the most recent passage does not say the place, or the scene stays in the same place' }],
    },
    {
      id: 'hora', tipo: 'choice', titulo: 'Time of day',
      pergunta: 'This is a children story told out loud that turns into a cartoon. What time of day is it NOW in the story? The last time said counts; if the person corrected themselves, what they said last counts. "Dia de sol" is day. Choose manter when the most recent passage says nothing about the time of day.',
      opcoes: [...HORAS.map((h) => ({ id: h.id, rotulo: h.nome, icone: h.icone, desc: h.desc })), { id: 'manter', rotulo: 'Keep', icone: '⏸️', desc: 'keep: the most recent passage does not say the time of day, or it stays the same' }],
    },
    {
      id: 'clima', tipo: 'choice', titulo: 'Weather',
      pergunta: 'This is a children story told out loud that turns into a cartoon. How is the weather NOW in the story? The last weather change said counts; if the person corrected themselves, what they said last counts. "Dia de sol" and "céu estrelado" are clear weather; nightfall does not change the weather. Choose manter when the most recent passage says nothing about the weather.',
      opcoes: [...CLIMAS.map((c) => ({ id: c.id, rotulo: c.nome, icone: c.icone, desc: c.desc })), { id: 'manter', rotulo: 'Keep', icone: '⏸️', desc: 'keep: the most recent passage does not say the weather, or it stays the same' }],
    },
    {
      id: 'humor', tipo: 'choice', titulo: 'Mood of the scene',
      pergunta: 'This is a children story told out loud that turns into a cartoon. What is the emotional mood of the scene NOW, in the most recent passage of the story? If the story turned ("parecia perigoso… mas era bonzinho"), the most recent one counts.',
      opcoes: HUMORES.map((h) => ({ id: h.id, rotulo: h.nome, icone: h.icone, desc: h.desc })),
    },
    {
      id: 'presente', tipo: 'noul', titulo: 'Is it on stage?', limiar: 0.5,
      pergunta: 'This is a children story told out loud that turns into a cartoon. Does the story mention the character or object below, and are they on stage NOW? Answer YES only when the story talks about them (by name, by one of the other names in the list, in the plural, or as "ele/ela" that clearly is them) and they did not leave afterwards; or when they were already on stage before this passage (list ja_estavam_em_cena) and the story does not say they left. Whoever the most recent passage just mentioned is not in that list yet and is also YES. Answer NO when the story never talks about them (the case for most characters in the catalog), when they went away, vanished, fled or flew far away, when they only appear negated ("não tinha nenhum dragão") or when the person corrected themselves ("era um gato… não, pera, era um cachorro" → the cat is NO): what they said last counts.',
    },
    {
      id: 'acao', tipo: 'choice', titulo: 'What they are doing',
      pergunta: 'This is a children story told out loud that turns into a cartoon. What is the character below doing NOW? Decide in this order: (1) if the most recent passage says what they do, that counts; (2) if it says what "todos", "todo mundo", "eles" or "os dois" do, that counts for them too; (3) if it says nothing about them, repeat the action they already do on screen (written below). If the person corrected themselves ("não, pera…"), what they said last counts. A taste stated in the story becomes an action: whoever loves cake or sweets is eating, whoever loves music is dancing. Whoever just arrived or showed up, doing nothing, is still.',
      opcoes: ACOES.map((a) => ({ id: a.id, rotulo: a.nome, icone: a.icone, desc: a.desc })),
    },
    {
      id: 'expressao', tipo: 'choice', titulo: 'Facial expression',
      pergunta: 'Which facial expression does the character show NOW in the most recent passage? Consider the emotions said, without changing what was not said. If the story does not describe their face or emotion, choose manter.',
      opcoes: [...EXPRESSOES_100.map((e) => ({ id: e.id, rotulo: e.nome, desc: `${e.nome}: eyes ${e.olhos}, eyebrows ${e.sobrancelhas}, mouth ${e.boca}` })), { id: 'manter', rotulo: 'Keep', desc: 'keep the current expression when the story does not describe the face' }],
    },
    {
      id: 'movimento', tipo: 'choice', titulo: 'Vehicle in movement',
      pergunta: 'This is a children story told out loud that turns into a cartoon. Is the vehicle below still or moving NOW, at the most recent point of the story? The last thing said about it counts (if the person corrected themselves, what they said last counts). If the story says nothing new about it, repeat the state it has on screen (written below).',
      opcoes: Object.entries(MOVIMENTOS).map(([id, desc]) => ({ id, desc })),
    },
  ],
  jogadas: {
    // on every pause in the speech: place, time of day, weather, mood + 1 "is it on stage?" per catalog item + the action of whoever is on
    // screen (the page sends the cast) or was just mentioned (found by the aliases)
    cena: {
      estado: (d) => {
        const c = lerCena(d);
        const historia = corta(d.historia, 900);
        return {
          historia,
          trecho_mais_recente: corta(d.novo || historia, 260),
          cena_antes_deste_trecho: {
            lugar: c.lugar ? nomeDe(LUGARES, c.lugar) : 'none yet',
            hora: nomeDe(HORAS, c.hora),
            tempo: nomeDe(CLIMAS, c.clima),
            ja_estavam_em_cena: c.elenco.map((e) => `${POR_ID[e.id].nome} (${(ACOES.find((a) => a.id === e.acao) || { nome: e.acao }).nome})`),
          },
        };
      },
      perguntas: (d) => {
        const c = lerCena(d);
        const naTela = new Set(c.elenco.map((e) => e.id));
        const acaoDe = Object.fromEntries(c.elenco.map((e) => [e.id, e.acao]));
        const trecho = corta(d.novo || d.historia, 500);
        // the targets of the turn come from the NEW passage: using the accumulated history kept the same
        // four places occupied forever and what was just said never came on stage.
        let recentes = citados(corta(trecho, 500), { prefereMc: !!d.modoMinecraft });
        if (!d.modoMinecraft) {
          // "Caldeirão", "Poção", "Gato Preto" exist in both lists: outside Minecraft the normal item counts,
          // and what only exists in blocks stays out (otherwise a fantasy scene gets Minecraft texture).
          recentes = recentes.flatMap((id) => {
            if (!id.startsWith('mc_')) return [id];
            const base = id.slice(3);
            return POR_ID[base] ? [base] : [];
          });
        }
        if (d.modoMinecraft) {
          // in blocks mode, "zumbi"/"esqueleto"/"lobo" mentioned mean the matching mc_ version
          const mc = recentes.filter((id) => id.startsWith('mc_'));
          const outros = recentes.filter((id) => !id.startsWith('mc_') && !mc.includes('mc_' + id));
          recentes = [...mc, ...outros];
        }
        const qs = [
          { chave: 'cenario', decisao: 'cenario', opcoes: opcoesComManter(LUGARES, c.lugar ? nomeDe(LUGARES, c.lugar) : 'no place yet', 'the place') },
          { chave: 'hora', decisao: 'hora', opcoes: opcoesComManter(HORAS, nomeDe(HORAS, c.hora), 'the time of day') },
          { chave: 'clima', decisao: 'clima', opcoes: opcoesComManter(CLIMAS, nomeDe(CLIMAS, c.clima), 'the weather') },
          { chave: 'humor', decisao: 'humor' },
        ];
        // "is it on stage?" only for whoever can be: mentioned in the story or already on screen.
        // With 460 items in the catalog, asking about all of them would blow up the call (and the cost) with no gain:
        // an item never mentioned and off screen is NO by definition, and that answer comes locally (no tokens).
        const citadosNaHistoria = new Set(citados(corta(d.historia, 900)));
        // Cap of four targets per passage: 4 environment decisions + presence and up to 2 decisions per character
        // keeps the active set within 16; everything else still comes from local logic or stays unchanged.
        const candidatos = [...new Set([...recentes, ...c.elenco.map((e) => e.id)])].filter((id) => POR_ID[id]);
        const ativos = new Set(candidatos.slice(0, 4));
        for (const it of CATALOGO) {
          if (!ativos.has(it.id)) {
            if (!naTela.has(it.id) && !citadosNaHistoria.has(it.id)) qs.push({ chave: 'p_' + it.id, decisao: 'presente', local: { type: 'noul', noul: 0 } });
            continue;
          }
          qs.push({ chave: 'p_' + it.id, decisao: 'presente', alvo: `${it.tipo === 'personagem' ? 'Character' : 'Object'}: ${it.nome} (also counts: ${it.apelidos.join(', ')}).` });
        }
        const quem = [...ativos];
        const personagensAtivos = quem.filter((id) => POR_ID[id].tipo === 'personagem').map((id) => POR_ID[id]);
        personagensAtivos.forEach((it) => {
          const id = it.id;
          const agora = naTela.has(id) ? (ACOES.find((a) => a.id === acaoDe[id]) || ACOES[0]).nome : 'not on stage yet (just mentioned)';
          qs.push({ chave: 'acao_' + id, decisao: 'acao', opcoes: acoesDoTrecho(contextoExpressao(trecho, it, personagensAtivos)).map((a) => ({ id: a.id, rotulo: a.nome, icone: a.icone, desc: a.desc })), alvo: `Character: ${it.nome} (also counts: ${it.apelidos.join(', ')}). What they are doing on stage now: ${agora}.` });
          const opcoesExpressao = expressoesDoTrecho(contextoExpressao(trecho, it, personagensAtivos));
          if (opcoesExpressao.length) {
            const expressao = naTela.has(id) ? c.elenco.find((e) => e.id === id)?.expressao || 'none indicated' : 'not on stage yet';
            qs.push({ chave: 'expressao_' + id, decisao: 'expressao', opcoes: opcoesExpressao, alvo: `Character: ${it.nome} (also counts: ${it.apelidos.join(', ')}). Current expression: ${expressao}.` });
          }
        });
        quem.filter((id) => POR_ID[id].veiculo).forEach((id) => {
          const it = POR_ID[id];
          const agora = naTela.has(id) ? acaoDe[id] : 'not on stage yet';
          qs.push({ chave: 'mov_' + id, decisao: 'movimento', opcoes: it.veiculo.map((m) => ({ id: m, desc: MOVIMENTOS[m] })), alvo: `Vehicle: ${it.nome} (also counts: ${it.apelidos.join(', ')}). State on stage now: ${agora}.` });
        });
        return qs;
      },
    },
  },
  testes: TESTES,
};
