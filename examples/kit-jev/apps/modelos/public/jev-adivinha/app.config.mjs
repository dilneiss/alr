// Jev Guess It — you describe a thing without saying its name and Jev tries to guess BEFORE you finish: on every
// pause in the speech, 197 guesses are weighed in a single call. To adapt: replace the CATALOGO with your products and it becomes
// "describe what you are looking for and the right product appears".

// 8 categories, ~24 items each (with lookalikes on purpose: pinguim × urso-polar × foca): [id, name shown, emoji, optional hint sent along with the name to Jev]
const CATALOGO = [
  { id: 'animais', rotulo: 'Animals', icone: '🐾', desc: 'a creature that really exists: mammal, bird, fish, reptile or insect (not a story character)', itens: [
    ['cachorro', 'cachorro', '🐶'], ['gato', 'gato', '🐱'], ['cavalo', 'cavalo', '🐴'], ['vaca', 'vaca', '🐮'], ['porco', 'porco', '🐷'],
    ['galinha', 'galinha', '🐔'], ['pinguim', 'pinguim', '🐧'], ['elefante', 'elefante', '🐘'], ['girafa', 'girafa', '🦒'], ['leao', 'leão', '🦁'],
    ['macaco', 'macaco', '🐒'], ['cobra', 'cobra', '🐍'], ['tubarao', 'tubarão', '🦈'], ['baleia', 'baleia', '🐋'], ['golfinho', 'golfinho', '🐬'],
    ['coruja', 'coruja', '🦉'], ['papagaio', 'papagaio', '🦜'], ['tartaruga', 'tartaruga', '🐢'], ['jacare', 'jacaré', '🐊'], ['abelha', 'abelha', '🐝'],
    ['urso_polar', 'urso-polar', '🐻‍❄️'], ['foca', 'foca', '🦭'], ['tigre', 'tigre', '🐅'], ['lobo', 'lobo', '🐺'], ['sapo', 'sapo', '🐸'], ['polvo', 'polvo', '🐙'],
  ] },
  { id: 'comidas', rotulo: 'Food and drinks', icone: '🍽️', desc: 'something you eat or drink', itens: [
    ['pizza', 'pizza', '🍕'], ['hamburguer', 'hambúrguer', '🍔'], ['sushi', 'sushi', '🍣'], ['macarrao', 'macarrão', '🍝'], ['pastel', 'pastel', '🥟', 'massa frita com recheio, de feira'],
    ['pao_de_queijo', 'pão de queijo', '🧀', 'bolinha de massa com queijo, mineira'], ['brigadeiro', 'brigadeiro', '🍫', 'docinho de chocolate de festa de aniversário'], ['pipoca', 'pipoca', '🍿'], ['sorvete', 'sorvete', '🍦'], ['bolo', 'bolo', '🎂'],
    ['melancia', 'melancia', '🍉'], ['banana', 'banana', '🍌'], ['abacate', 'abacate', '🥑'], ['cafe', 'café', '☕'], ['agua_de_coco', 'água de coco', '🥥'],
    ['ovo_frito', 'ovo frito', '🍳'], ['cachorro_quente', 'cachorro-quente', '🌭'], ['batata_frita', 'batata frita', '🍟'], ['feijoada', 'feijoada', '🍲', 'feijão preto com carnes, de sábado'], ['acai', 'açaí', '🫐', 'creme roxo gelado de fruta da Amazônia'],
    ['coxinha', 'coxinha', '🍗', 'salgado de frango em forma de gota, empanado'], ['tapioca', 'tapioca', '🫓', 'massa branca de goma, dobrada com recheio'], ['churrasco', 'churrasco', '🥩'], ['pudim', 'pudim', '🍮'], ['pao_frances', 'pão francês', '🥖'],
  ] },
  { id: 'objetos', rotulo: 'Objects', icone: '🏠', desc: 'a thing you have at home or use every day', itens: [
    ['televisao', 'televisão', '📺'], ['sofa', 'sofá', '🛋️'], ['cama', 'cama', '🛏️'], ['cadeira', 'cadeira', '🪑'], ['chuveiro', 'chuveiro', '🚿'],
    ['geladeira', 'geladeira', '🧊', 'eletrodoméstico que mantém a comida gelada'], ['chave', 'chave', '🔑'], ['despertador', 'despertador', '⏰'], ['celular', 'celular', '📱'], ['notebook', 'notebook', '💻'],
    ['caneta', 'caneta', '🖊️'], ['tesoura', 'tesoura', '✂️'], ['escova_de_dente', 'escova de dente', '🪥'], ['vassoura', 'vassoura', '🧹'], ['espelho', 'espelho', '🪞'],
    ['lampada', 'lâmpada', '💡'], ['guarda_chuva', 'guarda-chuva', '☂️'], ['ursinho', 'ursinho de pelúcia', '🧸'], ['martelo', 'martelo', '🔨'], ['violao', 'violão', '🎸'],
    ['relogio', 'relógio de pulso', '⌚'], ['oculos', 'óculos', '👓'], ['mochila', 'mochila', '🎒'], ['garfo', 'garfo', '🍴'], ['ventilador', 'ventilador', '🌀', 'aparelho com hélice que faz vento'],
  ] },
  { id: 'profissoes', rotulo: 'Professions', icone: '💼', desc: 'a job: what a person does to earn a living', itens: [
    ['medico', 'médico', '🧑‍⚕️'], ['professor', 'professor', '🧑‍🏫'], ['bombeiro', 'bombeiro', '🧑‍🚒'], ['policial', 'policial', '👮'], ['cozinheiro', 'cozinheiro', '🧑‍🍳'],
    ['agricultor', 'agricultor', '🧑‍🌾'], ['piloto', 'piloto de avião', '🧑‍✈️'], ['astronauta', 'astronauta', '🧑‍🚀'], ['mecanico', 'mecânico', '🧑‍🔧'], ['pedreiro', 'pedreiro', '👷'],
    ['cabeleireiro', 'cabeleireiro', '💇'], ['juiz', 'juiz', '🧑‍⚖️'], ['dentista', 'dentista', '🦷'], ['programador', 'programador', '🧑‍💻'], ['pintor', 'pintor de quadros', '🎨'],
    ['fotografo', 'fotógrafo', '📸'], ['cantor', 'cantor', '🎤'], ['jogador', 'jogador de futebol', '⚽'], ['motorista', 'motorista de táxi', '🚕'], ['carteiro', 'carteiro', '📬'],
    ['veterinario', 'veterinário', '🐕‍🦺'], ['enfermeiro', 'enfermeiro', '🩺'], ['cientista', 'cientista', '🧑‍🔬'], ['dj', 'DJ', '🎧'],
  ] },
  { id: 'lugares', rotulo: 'Places', icone: '📍', desc: 'a place you go to: nature, building or construction', itens: [
    ['praia', 'praia', '🏖️'], ['montanha', 'montanha', '🏔️'], ['ilha', 'ilha', '🏝️'], ['vulcao', 'vulcão', '🌋'], ['deserto', 'deserto', '🏜️'],
    ['floresta', 'floresta', '🌳'], ['hospital', 'hospital', '🏥'], ['escola', 'escola', '🏫'], ['estadio', 'estádio', '🏟️'], ['supermercado', 'supermercado', '🛒'],
    ['aeroporto', 'aeroporto', '🛫'], ['igreja', 'igreja', '⛪'], ['castelo', 'castelo', '🏰'], ['parque_diversoes', 'parque de diversões', '🎡'], ['circo', 'circo', '🎪'],
    ['banco', 'banco (agência)', '🏦'], ['restaurante', 'restaurante', '🍽️'], ['biblioteca', 'biblioteca', '📚'], ['zoologico', 'zoológico', '🦓'], ['espaco', 'espaço sideral', '🌌'],
    ['cinema', 'cinema', '🎬'], ['shopping', 'shopping', '🛍️'], ['padaria', 'padaria', '🥐'], ['cachoeira', 'cachoeira', '💦'], ['farmacia', 'farmácia', '💊'],
  ] },
  { id: 'esportes', rotulo: 'Sports and games', icone: '🏅', desc: 'a sport, game or play you practise', itens: [
    ['futebol', 'futebol', '⚽'], ['basquete', 'basquete', '🏀'], ['volei', 'vôlei', '🏐'], ['tenis', 'tênis', '🎾'], ['natacao', 'natação', '🏊'],
    ['surfe', 'surfe', '🏄'], ['skate', 'skate', '🛹'], ['boxe', 'boxe', '🥊'], ['judo', 'judô', '🥋'], ['ciclismo', 'ciclismo', '🚴'],
    ['xadrez', 'xadrez', '♟️'], ['truco', 'truco', '🃏', 'jogo de cartas com gritaria'], ['pipa', 'soltar pipa', '🪁'], ['boliche', 'boliche', '🎳'], ['pingue_pongue', 'pingue-pongue', '🏓'],
    ['ioio', 'ioiô', '🪀'], ['quebra_cabeca', 'quebra-cabeça', '🧩'], ['esconde_esconde', 'esconde-esconde', '🙈'], ['corrida', 'corrida', '🏃'], ['escalada', 'escalada', '🧗'],
    ['golfe', 'golfe', '⛳'], ['handebol', 'handebol', '🤾'], ['capoeira', 'capoeira', '🤸', 'luta e dança brasileira com berimbau'], ['sinuca', 'sinuca', '🎱'],
  ] },
  { id: 'veiculos', rotulo: 'Vehicles', icone: '🚦', desc: 'something that takes people or things from one place to another', itens: [
    ['carro', 'carro', '🚗'], ['onibus', 'ônibus', '🚌'], ['bicicleta', 'bicicleta', '🚲'], ['moto', 'moto', '🏍️'], ['aviao', 'avião', '✈️'],
    ['helicoptero', 'helicóptero', '🚁'], ['foguete', 'foguete', '🚀'], ['trem', 'trem', '🚂'], ['metro', 'metrô', '🚇'], ['navio', 'navio', '🚢'],
    ['veleiro', 'veleiro', '⛵'], ['canoa', 'canoa', '🛶'], ['trator', 'trator', '🚜'], ['ambulancia', 'ambulância', '🚑'], ['caminhao_bombeiro', 'caminhão de bombeiro', '🚒'],
    ['patinete', 'patinete', '🛴'], ['bondinho', 'bondinho (teleférico)', '🚠'], ['disco_voador', 'disco voador', '🛸'], ['caminhao', 'caminhão', '🚚'], ['submarino', 'submarino', '🤿', 'navio que anda debaixo da água'],
    ['trem_bala', 'trem-bala', '🚄'], ['carro_corrida', 'carro de corrida', '🏎️'], ['van', 'van', '🚐'], ['taxi', 'táxi', '🚖'],
  ] },
  { id: 'personagens', rotulo: 'Story beings', icone: '✨', desc: 'a being from legend, film, cartoon or holiday, that does not exist for real (includes robot, alien and dinosaur)', itens: [
    ['vampiro', 'vampiro', '🧛'], ['zumbi', 'zumbi', '🧟'], ['bruxa', 'bruxa', '🧙‍♀️'], ['fada', 'fada', '🧚'], ['sereia', 'sereia', '🧜‍♀️'],
    ['dragao', 'dragão', '🐉'], ['unicornio', 'unicórnio', '🦄'], ['fantasma', 'fantasma', '👻'], ['robo', 'robô', '🤖'], ['alienigena', 'alienígena', '👽'],
    ['papai_noel', 'Papai Noel', '🎅'], ['coelho_pascoa', 'Coelho da Páscoa', '🐰'], ['pirata', 'pirata', '🏴‍☠️'], ['super_heroi', 'super-herói', '🦸'], ['palhaco', 'palhaço', '🤡'],
    ['princesa', 'princesa', '👸'], ['rei', 'rei', '🤴'], ['genio', 'gênio da lâmpada', '🧞'], ['esqueleto', 'esqueleto', '💀'], ['dinossauro', 'dinossauro', '🦖'],
    ['anjo', 'anjo', '😇'], ['ninja', 'ninja', '🥷'], ['elfo', 'elfo', '🧝'], ['ogro', 'ogro', '👹'],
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
  marcas: ['imediato', 'volume', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#ff4fa3', acento2: '#ffc93c' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone, think of something (an animal, a food, a profession…) and describe it without saying the name. When Jev takes a shot, say "acertou" or "não é".',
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
