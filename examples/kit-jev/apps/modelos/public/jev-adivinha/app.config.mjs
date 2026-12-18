// Jev Guess It — you describe a thing without saying its name and Jev tries to guess BEFORE you finish: on every
// pause in the speech, 197 guesses are weighed in a single call. To adapt: replace the CATALOGO with your products and it becomes
// "describe what you are looking for and the right product appears".

// 8 categories, ~24 items each (with lookalikes on purpose: pinguim × urso-polar × foca): [id, name shown, emoji, optional hint sent along with the name to Jev]
const CATALOGO = [
  { id: 'animais', rotulo: 'Animals', icone: '🐾', desc: 'a creature that really exists: mammal, bird, fish, reptile or insect (not a story character)', itens: [
    ['cachorro', 'dog', '🐶'], ['gato', 'cat', '🐱'], ['cavalo', 'horse', '🐴'], ['vaca', 'cow', '🐮'], ['porco', 'pig', '🐷'],
    ['galinha', 'chicken', '🐔'], ['pinguim', 'penguin', '🐧'], ['elefante', 'elephant', '🐘'], ['girafa', 'giraffe', '🦒'], ['leao', 'lion', '🦁'],
    ['macaco', 'monkey', '🐒'], ['cobra', 'snake', '🐍'], ['tubarao', 'shark', '🦈'], ['baleia', 'whale', '🐋'], ['golfinho', 'dolphin', '🐬'],
    ['coruja', 'owl', '🦉'], ['papagaio', 'parrot', '🦜'], ['tartaruga', 'turtle', '🐢'], ['jacare', 'alligator', '🐊'], ['abelha', 'bee', '🐝'],
    ['urso_polar', 'polar bear', '🐻‍❄️'], ['foca', 'seal', '🦭'], ['tigre', 'tiger', '🐅'], ['lobo', 'wolf', '🐺'], ['sapo', 'frog', '🐸'], ['polvo', 'octopus', '🐙'],
  ] },
  { id: 'comidas', rotulo: 'Food and drinks', icone: '🍽️', desc: 'something you eat or drink', itens: [
    ['pizza', 'pizza', '🍕'], ['hamburguer', 'burger', '🍔'], ['sushi', 'sushi', '🍣'], ['macarrao', 'pasta', '🍝'], ['pastel', 'fried pastry', '🥟', 'fried dough with filling, from a street market'],
    ['pao_de_queijo', 'cheese bread', '🧀', 'small cheese dough ball, Brazilian'], ['brigadeiro', 'chocolate truffle', '🍫', 'chocolate sweet from birthday parties'], ['pipoca', 'popcorn', '🍿'], ['sorvete', 'ice cream', '🍦'], ['bolo', 'cake', '🎂'],
    ['melancia', 'watermelon', '🍉'], ['banana', 'banana', '🍌'], ['abacate', 'avocado', '🥑'], ['cafe', 'coffee', '☕'], ['agua_de_coco', 'coconut water', '🥥'],
    ['ovo_frito', 'fried egg', '🍳'], ['cachorro_quente', 'hot dog', '🌭'], ['batata_frita', 'french fries', '🍟'], ['feijoada', 'bean stew', '🍲', 'black beans with meats, Saturday dish'], ['acai', 'acai bowl', '🫐', 'cold purple cream from an Amazon fruit'],
    ['coxinha', 'chicken croquette', '🍗', 'breaded chicken snack shaped like a drop'], ['tapioca', 'tapioca', '🫓', 'white cassava crepe, folded with filling'], ['churrasco', 'barbecue', '🥩'], ['pudim', 'pudding', '🍮'], ['pao_frances', 'french bread', '🥖'],
  ] },
  { id: 'objetos', rotulo: 'Objects', icone: '🏠', desc: 'a thing you have at home or use every day', itens: [
    ['televisao', 'television', '📺'], ['sofa', 'sofa', '🛋️'], ['cama', 'bed', '🛏️'], ['cadeira', 'chair', '🪑'], ['chuveiro', 'shower', '🚿'],
    ['geladeira', 'fridge', '🧊', 'appliance that keeps food cold'], ['chave', 'key', '🔑'], ['despertador', 'alarm clock', '⏰'], ['celular', 'phone', '📱'], ['notebook', 'laptop', '💻'],
    ['caneta', 'pen', '🖊️'], ['tesoura', 'scissors', '✂️'], ['escova_de_dente', 'toothbrush', '🪥'], ['vassoura', 'broom', '🧹'], ['espelho', 'mirror', '🪞'],
    ['lampada', 'lamp', '💡'], ['guarda_chuva', 'umbrella', '☂️'], ['ursinho', 'teddy bear', '🧸'], ['martelo', 'hammer', '🔨'], ['violao', 'guitar', '🎸'],
    ['relogio', 'wristwatch', '⌚'], ['oculos', 'glasses', '👓'], ['mochila', 'backpack', '🎒'], ['garfo', 'fork', '🍴'], ['ventilador', 'fan', '🌀', 'device with blades that makes wind'],
  ] },
  { id: 'profissoes', rotulo: 'Professions', icone: '💼', desc: 'a job: what a person does to earn a living', itens: [
    ['medico', 'doctor', '🧑‍⚕️'], ['professor', 'teacher', '🧑‍🏫'], ['bombeiro', 'firefighter', '🧑‍🚒'], ['policial', 'police officer', '👮'], ['cozinheiro', 'cook', '🧑‍🍳'],
    ['agricultor', 'farmer', '🧑‍🌾'], ['piloto', 'pilot', '🧑‍✈️'], ['astronauta', 'astronaut', '🧑‍🚀'], ['mecanico', 'mechanic', '🧑‍🔧'], ['pedreiro', 'builder', '👷'],
    ['cabeleireiro', 'hairdresser', '💇'], ['juiz', 'judge', '🧑‍⚖️'], ['dentista', 'dentist', '🦷'], ['programador', 'programmer', '🧑‍💻'], ['pintor', 'painter', '🎨'],
    ['fotografo', 'photographer', '📸'], ['cantor', 'singer', '🎤'], ['jogador', 'football player', '⚽'], ['motorista', 'taxi driver', '🚕'], ['carteiro', 'mail carrier', '📬'],
    ['veterinario', 'vet', '🐕‍🦺'], ['enfermeiro', 'nurse', '🩺'], ['cientista', 'scientist', '🧑‍🔬'], ['dj', 'DJ', '🎧'],
  ] },
  { id: 'lugares', rotulo: 'Places', icone: '📍', desc: 'a place you go to: nature, building or construction', itens: [
    ['praia', 'beach', '🏖️'], ['montanha', 'mountain', '🏔️'], ['ilha', 'island', '🏝️'], ['vulcao', 'volcano', '🌋'], ['deserto', 'desert', '🏜️'],
    ['floresta', 'forest', '🌳'], ['hospital', 'hospital', '🏥'], ['escola', 'school', '🏫'], ['estadio', 'stadium', '🏟️'], ['supermercado', 'supermarket', '🛒'],
    ['aeroporto', 'airport', '🛫'], ['igreja', 'church', '⛪'], ['castelo', 'castle', '🏰'], ['parque_diversoes', 'amusement park', '🎡'], ['circo', 'circus', '🎪'],
    ['banco', 'bank', '🏦'], ['restaurante', 'restaurant', '🍽️'], ['biblioteca', 'library', '📚'], ['zoologico', 'zoo', '🦓'], ['espaco', 'outer space', '🌌'],
    ['cinema', 'cinema', '🎬'], ['shopping', 'shopping mall', '🛍️'], ['padaria', 'bakery', '🥐'], ['cachoeira', 'waterfall', '💦'], ['farmacia', 'pharmacy', '💊'],
  ] },
  { id: 'esportes', rotulo: 'Sports and games', icone: '🏅', desc: 'a sport, game or play you practise', itens: [
    ['futebol', 'football', '⚽'], ['basquete', 'basketball', '🏀'], ['volei', 'volleyball', '🏐'], ['tenis', 'tennis', '🎾'], ['natacao', 'swimming', '🏊'],
    ['surfe', 'surfing', '🏄'], ['skate', 'skateboarding', '🛹'], ['boxe', 'boxing', '🥊'], ['judo', 'judo', '🥋'], ['ciclismo', 'cycling', '🚴'],
    ['xadrez', 'chess', '♟️'], ['truco', 'truco cards', '🃏', 'card game with shouting'], ['pipa', 'kite flying', '🪁'], ['boliche', 'bowling', '🎳'], ['pingue_pongue', 'table tennis', '🏓'],
    ['ioio', 'yo-yo', '🪀'], ['quebra_cabeca', 'jigsaw puzzle', '🧩'], ['esconde_esconde', 'hide and seek', '🙈'], ['corrida', 'running', '🏃'], ['escalada', 'climbing', '🧗'],
    ['golfe', 'golf', '⛳'], ['handebol', 'handball', '🤾'], ['capoeira', 'capoeira', '🤸', 'Brazilian fight dance with music'], ['sinuca', 'pool', '🎱'],
  ] },
  { id: 'veiculos', rotulo: 'Vehicles', icone: '🚦', desc: 'something that takes people or things from one place to another', itens: [
    ['carro', 'car', '🚗'], ['onibus', 'bus', '🚌'], ['bicicleta', 'bicycle', '🚲'], ['moto', 'motorcycle', '🏍️'], ['aviao', 'airplane', '✈️'],
    ['helicoptero', 'helicopter', '🚁'], ['foguete', 'rocket', '🚀'], ['trem', 'train', '🚂'], ['metro', 'subway', '🚇'], ['navio', 'ship', '🚢'],
    ['veleiro', 'sailboat', '⛵'], ['canoa', 'canoe', '🛶'], ['trator', 'tractor', '🚜'], ['ambulancia', 'ambulance', '🚑'], ['caminhao_bombeiro', 'fire engine', '🚒'],
    ['patinete', 'scooter', '🛴'], ['bondinho', 'cable car', '🚠'], ['disco_voador', 'flying saucer', '🛸'], ['caminhao', 'truck', '🚚'], ['submarino', 'submarine', '🤿', 'ship that travels under water'],
    ['trem_bala', 'bullet train', '🚄'], ['carro_corrida', 'race car', '🏎️'], ['van', 'van', '🚐'], ['taxi', 'taxi', '🚖'],
  ] },
  { id: 'personagens', rotulo: 'Story beings', icone: '✨', desc: 'a being from legend, film, cartoon or holiday, that does not exist for real (includes robot, alien and dinosaur)', itens: [
    ['vampiro', 'vampire', '🧛'], ['zumbi', 'zombie', '🧟'], ['bruxa', 'witch', '🧙‍♀️'], ['fada', 'fairy', '🧚'], ['sereia', 'mermaid', '🧜‍♀️'],
    ['dragao', 'dragon', '🐉'], ['unicornio', 'unicorn', '🦄'], ['fantasma', 'ghost', '👻'], ['robo', 'robot', '🤖'], ['alienigena', 'alien', '👽'],
    ['papai_noel', 'Santa Claus', '🎅'], ['coelho_pascoa', 'Easter Bunny', '🐰'], ['pirata', 'pirate', '🏴‍☠️'], ['super_heroi', 'superhero', '🦸'], ['palhaco', 'clown', '🤡'],
    ['princesa', 'princess', '👸'], ['rei', 'king', '🤴'], ['genio', 'genie', '🧞'], ['esqueleto', 'skeleton', '💀'], ['dinossauro', 'dinosaur', '🦖'],
    ['anjo', 'angel', '😇'], ['ninja', 'ninja', '🥷'], ['elfo', 'elf', '🧝'], ['ogro', 'ogre', '👹'],
  ] },
];

const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };
const opcoesDaCategoria = (cat, fora = []) => [
  ...cat.itens.filter(([id]) => !fora.includes(id)).map(([id, nome, , pista]) => ({ id, desc: pista ? `${nome} (${pista})` : nome })),
  { id: 'nenhum', desc: 'none of these matches the clues' },
];

export default {
  id: 'jev-adivinha',
  titulo: 'Jev Guesses It',
  emoji: '🔮',
  categoria: 'ao-vivo',
  ordem: 0.2,
  resumo: 'Describe something without saying its name: at every pause in your speech, Jev weighs 197 guesses and tries to get it before you finish.',
  descricao: 'You talk, and on every pause a single call weighs 197 guesses across 8 categories, in ~0.4 s. The race shows Jev calibrated probabilities, and it only takes a shot when it passes 85%. Replace the catalog with your products and it becomes a search by description.',
  marcas: ['instant', 'volume', 'closed list', 'threshold'],
  motor: 'palco',
  tema: { acento: '#ff4fa3', acento2: '#ffc93c' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone, think of something (an animal, a food, a profession…) and describe it without saying the name. When Jev takes a shot, say "correct" or "that\'s not it".',
  },
  catalogo: CATALOGO,
  limiar: { arriscar: 0.85, folga: 3, minimoPalavras: 5 },
  contexto: {
    jogo: 'guessing game: the person describes a thing without saying its name and Jev tries to guess what it is',
  },
  decisoes: [
    {
      id: 'categoria', tipo: 'choice', titulo: 'Category',
      pergunta: 'The person is describing a thing WITHOUT saying its name (guessing game). What kind of thing is being described? Use every clue said so far. If the description is still too vague to know the kind, choose nao_sei.',
      opcoes: [...CATALOGO.map((c) => ({ id: c.id, rotulo: c.rotulo, icone: c.icone, desc: `${c.rotulo}: ${c.desc}` })), { id: 'nao_sei', rotulo: 'Not yet', icone: '❔', desc: 'cannot tell yet: the description is too vague' }],
    },
    {
      id: 'item', tipo: 'choice', titulo: 'Guess',
      pergunta: 'The person is describing a thing WITHOUT saying its name (guessing game). Assume the thing is from the category below: which of these items are they describing? Use every clue (look, size, where it is, what it is for, what it does, when it appears). If no item matches the clues, choose nenhum.',
      opcoes: opcoesDaCategoria(CATALOGO[0]),
    },
  ],
  jogadas: {
    // on every pause in the speech: 1 category question + 1 per category ("if it is from this category, which one is it?")
    palpite: {
      estado: (d) => {
        const nao = Array.isArray(d.ja_errou) ? d.ja_errou.slice(0, 12).map((x) => corta(x, 40)) : [];
        return { descricao_da_pessoa: corta(d.descricao, 700), ...(nao.length ? { nao_e_nenhum_destes: nao } : {}) };
      },
      perguntas: (d) => {
        const fora = Array.isArray(d.ja_errou_ids) ? d.ja_errou_ids.map(String) : [];
        return [
          { chave: 'categoria', decisao: 'categoria' },
          ...CATALOGO.map((c) => ({ chave: 'c_' + c.id, decisao: 'item', opcoes: opcoesDaCategoria(c, fora), alvo: `Categoria: «${c.rotulo}» — ${c.desc}.` })),
        ];
      },
    },
  },
  testes: [
    { titulo: 'penguin', jogada: 'palpite', dados: { descricao: 'é um bicho que vive no gelo, não voa e parece que anda de terno' }, esperado: { categoria: 'animais', c_animais: 'pinguim' } },
    { titulo: 'pizza', jogada: 'palpite', dados: { descricao: 'é uma comida redonda que vem cortada em fatias e tem queijo derretido em cima' }, esperado: { categoria: 'comidas', c_comidas: 'pizza' } },
    { titulo: 'desert', jogada: 'palpite', dados: { descricao: 'é um lugar com muita areia, mas não tem mar, é muito quente de dia e frio de noite' }, esperado: { categoria: 'lugares', c_lugares: 'deserto' } },
    { titulo: 'firefighter', jogada: 'palpite', dados: { descricao: 'é uma pessoa que trabalha apagando incêndio e às vezes tira gato de cima da árvore' }, esperado: { categoria: 'profissoes', c_profissoes: 'bombeiro' } },
    { titulo: 'rocket', jogada: 'palpite', dados: { descricao: 'leva gente para fora da Terra, sai soltando fogo para cima' }, esperado: { categoria: 'veiculos', c_veiculos: 'foguete' } },
    { titulo: 'vampire', jogada: 'palpite', dados: { descricao: 'não existe de verdade, bebe sangue, dorme num caixão e tem medo de alho' }, esperado: { categoria: 'personagens', c_personagens: 'vampiro' } },
    { titulo: 'broom', jogada: 'palpite', dados: { descricao: 'tem um cabo comprido e a gente usa para limpar o chão de casa' }, esperado: { categoria: 'objetos', c_objetos: 'vassoura' } },
    { titulo: 'surfing', jogada: 'palpite', dados: { descricao: 'um esporte que se faz no mar, em pé numa prancha, pegando onda' }, esperado: { categoria: 'esportes', c_esportes: 'surfe' } },
    { titulo: 'elephant', jogada: 'palpite', dados: { descricao: 'um bicho enorme, cinza, com orelhas grandes e uma tromba' }, esperado: { categoria: 'animais', c_animais: 'elefante' } },
    { titulo: 'coffee', jogada: 'palpite', dados: { descricao: 'uma bebida preta e quente que muita gente toma de manhã para acordar' }, esperado: { categoria: 'comidas', c_comidas: 'cafe' } },
    { titulo: 'alien', jogada: 'palpite', dados: { descricao: 'é verde, vem de outro planeta e chega num disco voador' }, esperado: { c_personagens: 'alienigena' } },
    { titulo: 'supermarket', jogada: 'palpite', dados: { descricao: 'é o lugar onde a gente empurra um carrinho e compra a comida da semana' }, esperado: { categoria: 'lugares', c_lugares: 'supermercado' } },
    { titulo: 'tractor', jogada: 'palpite', dados: { descricao: 'um veículo grande com rodas enormes que trabalha na fazenda puxando o arado' }, esperado: { categoria: 'veiculos', c_veiculos: 'trator' } },
    { titulo: 'chess', jogada: 'palpite', dados: { descricao: 'um jogo de tabuleiro com rei, rainha, cavalo e torre' }, esperado: { categoria: 'esportes', c_esportes: 'xadrez' } },
    { titulo: 'dentist', jogada: 'palpite', dados: { descricao: 'a pessoa que cuida dos seus dentes e tem aquela cadeira com motorzinho' }, esperado: { categoria: 'profissoes', c_profissoes: 'dentista' } },
    { titulo: 'still vague', jogada: 'palpite', dados: { descricao: 'é uma coisa' }, esperado: { categoria: 'nao_sei' } },
    { titulo: 'penguin already refused', jogada: 'palpite', dados: { descricao: 'é um bicho que vive no gelo, não voa e parece que anda de terno', ja_errou: ['pinguim'], ja_errou_ids: ['pinguim'] }, esperado: { categoria: 'animais' } },
  ],
};
