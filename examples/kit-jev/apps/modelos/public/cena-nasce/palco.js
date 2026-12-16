// Speak and the Scene Appears: tell a story and watch it become a cartoon. At every pause, one scene call
// lets Jev update the setting like a pop-up book, change the sky with the time of day, turn weather into particles,
// adjust lighting to match the time and weather, and bring characters in and out as they act.
import { desenho, cabecaDe, DEFS, resolverAparencia, camadasAparencia } from './bonecos.js';
import { cenario as desenharCenario } from './cenarios.js';
import { criarClima } from './clima.js';
import { tocarSomBloco, tocarSomPop, tocarSomDano, tocarSomLevelUp } from './audio-minecraft.js';
import { ROTEIROS, roteirosDoModo } from './roteiros.mjs';
import { criarPlayer } from './reproduzir.js';
import { citadosFortes } from './app.config.mjs';


// Demo story (▶): two surprises — snow on the beach and a dragon who only wanted cake.
const DEMO = [
  'Era uma vez uma menina que morava numa fazenda com o seu cachorro.',
  'Num dia de sol, os dois foram passear na praia.',
  'O cachorro corria atrás das ondas e a menina ria sem parar.',
  'De repente, começou a nevar!',
  'Os dois fizeram um boneco de neve e dançaram de alegria.',
  'Quando a noite chegou, apareceu um dragão enorme! A menina ficou com medo.',
  'Mas o dragão era bonzinho, e adorava comer bolo!',
  'A neve parou, o céu se encheu de estrelas e todos dormiram felizes. Fim!',
];
// Ready-made story starters on the blank page use the same voice-input flow.
const MUNDO_L = 1600, MUNDO_A = 900;
const PROF = { longe: 0.22, meio: 0.55, perto: 1, frente: 1.35, luzes: 0.55 };
const CHAO_PERS = 716, CHAO_FUNDO = 664, CHAO_FRENTE = 742;
const ESCALA = { personagem: 1.25, objeto: 1.1 };      // On-stage size; the catalog stores base height.
const FALAS_ACAO = { parado: 'standing still', andando: 'walking', correndo: 'running', pulando: 'jumping', voando: 'flying', nadando: 'swimming', dormindo: 'sleeping', dancando: 'dancing', chorando: 'crying', rindo: 'laughing', com_medo: 'scared', bravo: 'angry', comendo: 'eating' };
// UI labels use stable catalog IDs; nome/apelidos remain Brazilian Portuguese for speech matching.
const ROTULOS_CATALOGO_EN = {
  menina: 'girl', menino: 'boy', vovo: 'grandmother', cachorro: 'dog', gato: 'cat', dragao: 'dragon', robo: 'robot', alienigena: 'alien', fantasma: 'ghost', pirata: 'pirate', astronauta: 'astronaut', sereia: 'mermaid', unicornio: 'unicorn', dinossauro: 'dinosaur', coruja: 'owl', macaco: 'monkey', leao: 'lion', sapo: 'frog', pinguim: 'penguin', bruxa: 'witch', mago: 'wizard', fada: 'fairy', super_heroi: 'superhero', zumbi: 'zombie', esqueleto: 'skeleton', castelo: 'castle', casa: 'house', arvore: 'tree', palmeira: 'palm tree', barco: 'boat', foguete: 'rocket', disco_voador: 'flying saucer', carro: 'car', bolo: 'cake', presente: 'gift', bau: 'treasure chest', balao: 'balloon', flor: 'flower', cogumelo: 'mushroom', boneco_neve: 'snowman', professora: 'teacher', medico: 'doctor', enfermeira: 'nurse', bombeiro: 'firefighter', policial: 'police officer', carteiro: 'mail carrier', padeiro: 'baker', cozinheiro: 'cook', dentista: 'dentist', veterinario: 'veterinarian', engenheiro: 'engineer', cientista: 'scientist', astronomo: 'astronomer', piloto: 'pilot', motorista: 'driver', jogador: 'soccer player', bailarina: 'ballerina', cantor: 'singer', musico: 'musician', pintor: 'painter', escritor: 'writer', fotografo: 'photographer', jornalista: 'journalist', advogado: 'lawyer', juiz: 'judge', garcom: 'waiter', vendedor: 'salesperson', caixa: 'cashier', agricultor: 'farmer', pescador: 'fisher', soldado: 'soldier', guardiao: 'traffic officer', carteiro_ajudante: 'delivery person', mecanico: 'mechanic', eletricista: 'electrician', encanador: 'plumber', programador: 'programmer', professor_edf: 'PE teacher', atleta: 'athlete', nadador: 'swimmer', ciclista: 'cyclist', carteira_velha: 'elderly woman', senhor_idoso: 'elderly man', bebe: 'baby', crianca: 'child', amigo: 'friend', irmao: 'brother', mae: 'mother', pai: 'father', tio: 'uncle', primo: 'cousin', avo_idoso: 'grandfather', gemeos_id: 'twins', heroi_cidade: 'city hero', mago_real: 'party magician', palhaco: 'clown', dublador: 'host', astronauta_real: 'cosmonaut', mergulhador: 'diver', domador: 'animal trainer', guia: 'tour guide', porco: 'pig', vaca: 'cow', galinha: 'chicken', pato: 'duck', ovelha: 'sheep', cavalo: 'horse', coelho: 'rabbit', urso: 'bear', urso_polar: 'polar bear', panda: 'panda', tigre: 'tiger', elefante: 'elephant', girafa: 'giraffe', zebra: 'zebra', lobo: 'wolf', raposa: 'fox', jacare: 'alligator', tartaruga: 'turtle', polvo: 'octopus', golfinho: 'dolphin', baleia: 'whale', tubarao: 'shark', peixe: 'fish', peixe_palhaco: 'clownfish', caranguejo: 'crab', estrela_do_mar: 'starfish', formiga: 'ant', abelha: 'bee', borboleta: 'butterfly', joaninha: 'ladybug', aranha: 'spider', escorpiao: 'scorpion', cobra: 'snake', lagarto: 'lizard', tatu: 'armadillo', morcego: 'bat', aguia: 'eagle', papagaio: 'parrot', tucano: 'toucan', avestruz: 'ostrich', cisne: 'swan', pavao: "peafowl", flamingo: 'flamingo', camelo: 'camel', lama: 'llama', esquilo: 'squirrel', rato: 'mouse', hamster: 'hamster', porco_espinho: 'porcupine', gamba: 'skunk', bode: "billy goat", ganso: 'goose', pintinho: 'chick', peru: 'turkey', corvo: 'crow', pomba: 'dove', minhoca: 'earthworm', caracol: 'snail', grilo: 'cricket', libelula: 'dragonfly', mochila: 'backpack', lapis: 'pencil', caderno: 'notebook', livro: 'book', bola: 'ball', bola_basquete: 'basketball', bicicleta: 'bicycle', patinete: 'scooter', skate: 'skateboard', chuteira: 'soccer cleat', chapeu: 'hat', guarda_chuva: 'umbrella', oculos: 'glasses', relogio: 'watch', telefone: 'phone', computador: 'computer', televisao: 'TV', radio: 'radio', camera: 'camera',
};
const ROTULOS_CATEGORIA_EN = {
  personagem: {
    panda: "panda",
    zebra: "zebra",
    flamingo: "flamingo",
    hamster: "hamster",
    capivara: "capybara",
    tamandua: "tamandua",
    preguica: "sloth",
    onca: "jaguar",
    lontra: "otter",
    foca: "seal",
    morsa: "walrus",
    canguru: "kangaroo",
    coala: "koala",
    camaleao: "chameleon",
    iguana: "iguana",
    arraia: "stingray",
    agua_viva: "jellyfish",
    lula: "squid",
    camarao: "shrimp",
    lagosta: "lobster",
    siri: "blue crab",
    ostra: "oyster",
    beija_flor: "hummingbird",
    sabia: "thrush",
    pica_pau: "woodpecker",
    arara: "macaw",
    cacatua: "cockatoo",
    galo: "rooster",
    marreco: "mallard",
    orca: "orca",
    cavalo_marinho: "seahorse",
    carpa: "carp",
    bagre: "catfish",
    sardinha: "sardine",
    quati: "coati",
    veado: "deer",
    anta: "tapir",
    mico_leao: "golden lion tamarin",
    lemure: "lemur",
    suricato: "meerkat",
    hiena: "hyena",
    gazela: "gazelle",
    bisao: "bison",
    rinoceronte: "rhinoceros",
    hipopotamo: "hippopotamus",
    gorila: "gorilla",
    orangotango: "orangutan",
    babuino: "baboon",
    pavao_real: "blue peacock",
    pelicano: "pelican",
    gaivota: "seagull",
    coruja_buraqueira: "burrowing owl",
    tartaruga_marinha: "sea turtle",
    pinguim_imperador: "emperor penguin",
    urso_pardo: "brown bear",
    javali: "wild boar",
    carneiro: "ram",
    cabra: "nanny goat",
    potro: "foal",
    bezerro: "calf",
    leitao: "piglet",
    filhote: "young animal",
    mc_steve: "Steve",
    mc_alex: "Alex",
    mc_creeper: "Creeper",
    mc_zumbi: "Minecraft zombie",
    mc_esqueleto: "Minecraft skeleton",
    mc_aranha: "Minecraft spider",
    mc_enderman: "Enderman",
    mc_blaze: "Blaze",
    mc_ghast: "Ghast",
    mc_slime: "Slime",
    mc_magma_cube: "Magma Cube",
    mc_bruxa: "Swamp Witch",
    mc_villager: "Villager",
    mc_ferreiro: "Village Blacksmith",
    mc_bibliotecario: "Librarian",
    mc_golem_ferro: "Iron Golem",
    mc_boneco_neve: "Snow Golem",
    mc_wither: "Wither",
    mc_ender_dragon: "Ender Dragon",
    mc_porco: "Minecraft pig",
    mc_vaca: "Minecraft cow",
    mc_ovelha: "Minecraft sheep",
    mc_galinha: "Minecraft chicken",
    mc_cavalo: "Minecraft horse",
    mc_burro: "Minecraft donkey",
    mc_lhama: "Minecraft llama",
    mc_lobo: "Minecraft wolf",
    mc_gato: "Minecraft cat",
    mc_raposa: "Minecraft fox",
    mc_panda: "Minecraft panda",
    mc_urso_polar: "Minecraft polar bear",
    mc_axolote: "Axolotl",
    mc_abelha: "Minecraft bee",
    mc_polvo: "Minecraft octopus",
    mc_golfinho: "Minecraft dolphin",
    mc_tartaruga: "Minecraft turtle",
    mc_strider: "Strider",
    mc_guardian: "Guardian",
    mc_afogado: "Drowned",
    mc_piglin: "Piglin",
    mc_hoglin: "Hoglin",
    mc_vex: "Vex",
    mc_evoker: "Summoner",
    mc_pillager: "Looter",
    mc_vindicator: "Vindicator",
    mc_ravager: "Devastating",
    mc_silverfish: "Moth",
    mc_endermite: "Endermite",
    mc_creeper_eletrico: "Charged Creeper",
    mc_zumbi_bebe: "Baby Zombie",
    mc_aldeao_bebe: "Baby Villager",
    mc_cavalo_esqueleto: "Skeleton Horse",
    mc_morcego: "Minecraft Bat",
    mc_papagaio: "Minecraft parrot",
    mc_zumbi_cavalo: "Zombie Horse",
    mc_esqueleto_wither: "Wither Skeleton",
    mc_peixe_tropical: "Tropical Fish",
    mc_axolote_rosa: "Pink Axolotl",
    mc_gato_preto: "Black Cat",
    mc_aldeao_agricultor: "Farmer Villager",
    mc_warden: "Warden",
    mc_allay: "Allay",
    mc_frog: "Mangrove Frog",
    mc_tadpole: "Tadpole",
    mc_goat: "Mountain Goat",
    mc_camel: "Minecraft camel",
    mc_sniffer: "sniffer",
    mc_breeze: "Breeze",
    mc_armadillo: "Minecraft Armadillo",
    mc_bogged: "Jammed",
    mc_creaking: "Creaking",
    mc_glow_squid: "Shiny Squid",
    mc_elder_guardian: "Elder Guardian",
    mc_salmon: "Salmon",
    mc_cod: "Cod",
    mc_pufferfish: "Puffer fish",
    mc_ocelot: "Ocelot",
    mc_trader_llama: "Merchant's Llama",
    mc_wandering_trader: "Traveling Merchant",
    mc_zombie_villager: "Zombie Villager",
    mc_husk: "Mummy",
    mc_stray: "Wandering",
    mc_phantom: "Winged Ghost",
    mc_illusioner: "Minecraft Illusionist",
    mc_piglin_brute: "Piglin Brutes",
    mc_zombified_piglin: "Zombified Piglin",
    mc_zoglin: "Zoglin",
    mc_mooshroom: "Mushroom Cow",
    mc_cartographer: "Cartographer Villager",
    mc_cleric: "Cleric Villager",
    mc_fisherman: "Fishing Villager",
    mc_shepherd: "Shepherd Villager",
    mc_weaponsmith: "Armorer Villager",
    mc_mason: "Bricklayer Villager",
    mc_fletcher: "Villager Flecheiro",
    mc_leatherworker: "Leather Villager",
    mc_toolsmith: "Villager Toolsmith",
    mc_butcher: "Butcher Villager",
    mc_zombie_horse: "Wild Zombie Horse",
    mc_skeleton_horse2: "Lightning Skeleton Horse",
    mc_baby_piglin: "Baby Piglin",
    mc_baby_hoglin: "Hoglin Baby",
    mc_baby_zombie: "Small Baby Zombie",
    mc_snow_golem2: "Snow Golem with Pumpkin",
    mc_iron_golem2: "Large Iron Golem",
    mc_bee2: "worker bee",
    mc_wolf_selvagem: "Wild Wolf",
    mc_cat_preto: "Pet Cat",
    mc_panda_bebe: "Baby Panda",
    mc_turtle_baby: "Baby Turtle",
    mc_axolotl_baby: "Baby Axolotl",
    mc_bat_caverna: "Cave Bat",
    mc_endermite2: "Big End Pet",
    mc_shulker_bullet: "Shulker projectile",
    mc_blaze_pequeno: "Small Blaze",
    mc_ghast_bebe: "Ghast Baby",
    mc_wither_esqueleto: "Strong Wither Skeleton",
    mc_dragon_filhote: "Dragon cub",
    mc_guardiao_mar: "Monument Guardian",
    pers_guerreiro: "Armor Warrior",
    pers_paladino: "Paladin of Light",
    pers_arqueiro: "Forest Archer",
    pers_cavaleiro: "Royal Knight",
    pers_mago_anciao: "Elder Mage",
    pers_feiticeira: "Elemental Sorceress",
    pers_necromante: "Necromancer",
    pers_bardo: "Troubadour Bard",
    pers_clerigo: "Holy Cleric",
    pers_ladino: "Stealth Rogue",
    pers_druida: "Druid of the Woods",
    pers_ninja: "Shadow Ninja",
    pers_samurai: "Honored Samurai",
    pers_viking: "Viking Warrior",
    pers_gladiador: "Arena Gladiator",
    pers_pirata_capitao: "Pirate Captain",
    pers_rei: "Sovereign King",
    pers_rainha: "Sovereign Queen",
    pers_princesa_valente: "Adventurer Princess",
    pers_principe: "Crown Prince",
    pers_ciborgue: "Enhanced Cyborg",
    pers_piloto_estelar: "Star Pilot",
    pers_soldado_futuro: "Futuristic Soldier",
    pers_cientista_louco: "Mad Scientist",
    pers_cacador_recompensas: "Bounty Hunter",
    pers_mutante: "Mutant with Powers",
    pers_androide: "Sentinel Android",
    pers_hacker: "Cyber Hacker",
    pers_piloto_mecha: "Mecha Pilot",
    pers_mercenario_espacial: "Galactic Mercenary",
    pers_explorador_alien: "Alien Explorer",
    pers_comandante_nave: "Ship Commander",
    pers_clone_soldado: "Infantry Clone",
    pers_engenheiro_mecatronico: "Mechatronic Engineer",
    pers_medico_espacial: "Space Doctor",
    pers_guarda_intergalactico: "Intergalactic Guard",
    pers_minerador_asteroide: "Asteroid Miner",
    pers_robo_patrulha: "Patrol Robot",
    pers_viajante_tempo: "Time Traveler",
    pers_agente_cosmico: "Cosmic Agent",
    pers_farao: "Golden Pharaoh",
    pers_mumia: "Ancestral Mummy",
    pers_imperador_romano: "Roman Emperor",
    pers_mosqueteiro: "Elegant Musketeer",
    pers_xerife: "Fearless Sheriff",
    pers_pistoleiro: "Old West Gunslinger",
    pers_cacique: "Warrior Chief",
    pers_guerreiro_maia: "Mayan Warrior",
    pers_templario: "Knight Templar",
    pers_alquimista: "Mystic Alchemist",
    pers_filosofo: "Ancient Philosopher",
    pers_guarda_real: "Royal Guard of the Tower",
    pers_curupira: "Curupira da Floresta",
    pers_saci: "Saci Playful",
    pers_lobisomem: "Transformed Werewolf",
    pers_vampiro: "Vampire Lord",
    pers_cacador_monstros: "Monster Hunter",
    pers_monge_shaolin: "Shaolin Monk",
    pers_esgrimista_mestre: "Master Fencer",
    pers_gladiatriz: "Undefeated Gladiatrix",
    pers_detetive: "Private Detective",
    pers_espiao: "Secret Spy",
    pers_salva_vidas: "Beach Lifeguard",
    pers_reporter: "Investigative Reporter",
    pers_arqueologo: "Explorer Archaeologist",
    pers_capitao_navio: "Ship Captain",
    pers_maquinista: "Locomotive Driver",
    pers_piloto_comercial: "Airline Pilot",
    pers_paraquedista: "Acrobatic Parachutist",
    pers_alpinista: "Mountain Climber",
    pers_astronauta_nasa: "Mission Astronaut",
    pers_guarda_florestal: "Forest Guard",
    pers_policial_tatico: "Operations Police",
    pers_bombeiro_heroi: "First Aid Firefighter",
    pers_chef_gourmet: "Executive Chef",
    pers_mestre_obras: "Master of Construction",
    pers_juiz_tribunal: "Court Judge",
    pers_cirurgiao: "Master Surgeon",
    pers_mergulhador_profundo: "Deep Diver",
    pers_cientista_quimico: "Chemical Researcher",
    pers_steve_guerreiro: "Armor Steve",
    pers_alex_aventureira: "Alex with Bow",
    pers_aldeao_mestre: "Patriarch Villager",
    pers_piglin_guerreiro: "Piglin Soldier",
    pers_pillager_balista: "Pillager with Crossbow",
    pers_evoker_mestre: "Fang Summoner",
    pers_vindicator_furioso: "Vindicator with Ax",
    pers_golem_ferro_guardiao: "Village Guardian Golem",
    pers_esqueleto_arqueiro: "Skeleton Sniper",
    pers_zumbi_couro: "Helmet Zombie",
    pers_bruxa_pantano: "Witch of Magic Potions",
    pers_afogado_tridente: "Drowned with Trident",
    pers_cavaleiro_esqueleto_mc: "Mounted Skeleton Knight",
    pers_elfo_arqueiro: "Moon Archer Elf",
    pers_anao_minerador: "Ax Mining Dwarf",
    pers_orc_guerreiro: "Orc Tribal Warrior",
    pers_troll_montanha: "Mountain Troll",
    pers_gigante_colosso: "Hill Giant",
    pers_herobrine: "Dark Legend",
    pers_mestre_sombras: "Shadow Master",
    anim_onca_pintada: "Predator Jaguar",
    anim_capivara_lider: "Sentinel Capybara",
    anim_tamandua_bandeira: "Giant Anteater",
    anim_bicho_preguica: "Tree Sloth",
    anim_mico_leao_ouro: "Agile Golden Lion Tamarin",
    anim_arara_azul_selva: "Winged Hyacinth Macaw",
    anim_tucano_toco: "Orange Bill Toucan",
    anim_anta_pantaneira: "Pantanal tapir",
    anim_jaguatirica_veloz: "Painted Ocelot",
    anim_quati_curioso: "Coati do Bando",
    anim_tatu_bola_blindado: "Curled Up Armadillo",
    anim_lobo_guara: "Cerrado Maned Wolf",
    anim_ariranha_rio: "Pantanal Giant Otter",
    anim_jacare_acu: "Black caiman",
    anim_cobra_jiboia: "Boa constrictor",
    anim_sapo_cururu: "Nocturnal Cane Toad",
    anim_macaco_prego: "Smart Capuchin Monkey",
    anim_sucuarana: "Brown Cougar",
    anim_papagaio_verdadeiro: "True Talking Parrot",
    anim_camaleao_folha: "Camouflaged Chameleon",
    anim_leao_majestoso: "Majestic Lion",
    anim_leoa_cacadora: "Fast Lioness",
    anim_tigre_bengala: "Striped Bengal Tiger",
    anim_leopardo_arvore: "Agile Leopard",
    anim_elefante_africano: "Ivory Tusk Elephant",
    anim_girafa_alta: "Long Neck Giraffe",
    anim_zebra_savana: "Black Striped Zebra",
    anim_rinoceronte_negro: "Horned Rhinoceros",
    anim_hipopotamo_rio: "Protective Hippo",
    anim_guepardo_acelerado: "Cheetah in Drag",
    anim_hiena_risonha: "Savannah Spotted Hyena",
    anim_gorila_costas_prata: "Silverback Gorilla",
    anim_chimpanze_esperto: "Curious Chimpanzee",
    anim_babuino_lider: "Sacred Baboon",
    anim_gazela_saltadora: "Thomson's gazelle",
    anim_avestruz_corredor: "Fast Giant Ostrich",
    anim_javali_africano: "Bent-Tusked Boar",
    anim_bufalo_africano: "Angry African Buffalo",
    anim_suricato_sentinela: "Meerkat on Alert",
    anim_lemure_cauda_anel: "Ring-tailed Lemur",
    anim_baleia_azul_colosso: "Colossal Blue Whale",
    anim_tubarao_branco_rei: "Ferocious Great White Shark",
    anim_tubarao_martelo_oceano: "Hammerhead Shark",
    anim_orca_predadora: "Arctic Orca Hunter",
    anim_golfinho_nariz_garrafa: "Bottlenose Dolphin",
    anim_polvo_colossal: "Octopus of the Deep",
    anim_arraia_manta_gigante: "Giant Manta Ray",
    anim_peixe_espada_veloz: "Swimming Swordfish",
    anim_cavalo_marinho_coral: "Coral Seahorse",
    anim_pinguim_imperador_polar: "Royal Emperor Penguin",
    anim_urso_polar_gigante: "Glacier Polar Bear",
    anim_foca_artica_branca: "Arctic Rock Seal",
    anim_morsa_presas_ouro: "Giant Ice Walrus",
    anim_caranguejo_real_vermelho: "King Crab of the Deep",
    anim_tartaruga_marinha_ancia: "Elder Sea Turtle",
    anim_agua_viva_brilhante: "Bioluminescent Jellyfish",
    anim_narval_chifre_mar: "Unicorn Narwhal of the Sea",
    anim_lontra_marinha_brinca: "Algae Sea Otter",
    anim_lula_colossal_abismo: "Colossal Squid of the Abyss",
    anim_peixe_palhaco_anemona: "Anemone Clownfish",
    anim_cavalo_puro_sangue: "Thoroughbred Racing Horse",
    anim_potro_brincalhao: "Jumping Foal",
    anim_cao_pastor_fiel: "Sheep Shepherd Dog",
    anim_gato_siames_elegante: "Blue-Eyed Siamese Cat",
    anim_vaca_leiteira_pintas: "Spotted Dairy Cow",
    anim_bezerro_curioso: "Playful Little Calf",
    anim_touro_bravo_chifre: "Bull of the Farm",
    anim_ovelha_la_fofa: "Soft Wool Sheep",
    anim_carneiro_montes_chifre: "Spiral Mountain Sheep",
    anim_bode_barbudo_sitio: "Smart Bearded Goat",
    anim_cabra_leiteira_mansa: "Gentle Dairy Goat",
    anim_porco_rosado_lama: "Cheerful Pink Pig",
    anim_leitaozinho_manhoso: "Cute Little Piglet",
    anim_galo_cantador_manha: "Morning Singing Rooster",
    anim_galinha_carijo_ninho: "Speckled hen on nest",
    anim_pintinho_amarelinho: "Curious Yellow Chick",
    anim_pato_branco_lagoa: "White Swimming Duck",
    anim_marreco_selvagem_lago: "Colorful Wild Mallard",
    anim_ganso_vigilante_guarda: "Yard Watcher Goose",
    anim_burro_trabalhador_carga: "Meek Working Donkey",
    anim_dragao_fogo_rubro: "Flaming Red Dragon",
    anim_dragao_gelo_azul: "Crystalline Ice Dragon",
    anim_unicornio_pegaso_asado: "Winged Unicorn Pegasus",
    anim_fenix_flamejante_fogo: "Phoenix of Burning Ashes",
    anim_grifo_guardiao_reino: "Griffin Guardian of the Heights",
    anim_quimera_ancestral: "Ancient Chimera",
    anim_cerberus_tres_cabecas: "Cerberus Guardian Dog",
    anim_tiranossauro_rex_selva: "Colossal Tyrannosaurus Rex",
    anim_velociraptor_veloz: "Velociraptor Fast Hunter",
    anim_triceratops_chifres: "Triceratops with Bone Shield",
    anim_pterodactilo_asa_ceu: "Prehistoric Winged Pterodactyl",
    anim_braquiossauro_pescoco: "Gentle Giant Brachiosaurus",
    anim_mc_lobo_domesticado: "Red Collar Wolf",
    anim_mc_cavalo_esqueleto_raio: "Storm Bone Horse",
    anim_mc_axolote_azul_raro: "Mythical Blue Axolotl",
    anim_mc_panda_bambu_comilao: "Bamboo Rolling Panda",
    anim_mc_camelo_duas_selas: "Two-Person Camel",
    anim_mc_dragao_end_cristal: "End Dragon with Dark Wings",
    anim_mc_wither_tres_cranios: "Wither of the Three Skulls",
    anim_mc_sniffer_antigo: "Sniffer with Ancient Flower",
    apresentador: "Commercial Presenter",
    tecnico_celular: "Cellular Specialist Technician",
    analista_dados: "Big Data Engineer",
    atendente_recepcao: "Professional Attendant",
    chapeuzinho: "Little Riding Hood",
    lobo_mau: "big bad wolf",
    vovo_chapeuzinho: "Red Riding Hood's grandmother",
    cacador_chapeuzinho: "Little Red Riding Hood's hunter",
    porquinho_pratico: "Practical Piggy",
    porquinho_medio: "Middle Pig",
    porquinho_brincalhao: "Playful Pig",
    lobo_dos_porquinhos: "wolf",
    rapunzel: "Rapunzel",
    bruxa_rapunzel: "sorceress",
    principe_rapunzel: "Rapunzel's prince",
    cinderela: "Cinderella",
    madrasta: "stepmother",
    fada_madrinha: "fairy godmother",
    principe_cinderela: "Cinderella's prince",
    irma_feia_1: "ugly sister",
    branca_de_neve: "Snow White",
    rainha_ma: "evil queen",
    cacador_branca: "Snow White's hunter",
    anao_1: "dwarf",
    principe_branca: "Snow White's prince",
    bela_adormecida: "Sleeping Beauty",
    bruxa_ma: "bad fairy",
    principe_bela: "Belle's prince",
    rei_bela: "king",
    joao: "John",
    maria: "Maria",
    bruxa_do_pao: "gingerbread witch",
    pai_lenhador: "lumberjack father",
    patinho_feio: "ugly duckling",
    pata_mae: "paw",
    bela: "Bela",
    fera: "Beast",
    pai_bela: "Bela's father",
    roseira_encantada: "rose bush",
    ali_baba: "Ali Baba",
    chefe_ladroes: "boss of thieves",
    morgiana: "Morgiana",
    aladim: "Aladdin",
    genio: "genius",
    jasmine: "princess jasmine",
    sultao: "sultan",
    simbad: "Sinbad",
    roc: "rock bird",
    sereia_simbad: "mermaid",
    saci: "Saci",
    curupira: "Curupira",
    curupira_floresta: "Curupira",
    cacador_curupira: "Curupira's hunter",
    iara: "Iara",
    pescador_iara: "fisherman",
    boitata: "Boitatá",
    campones_boitata: "peasant",
    mula: "headless mule",
    padre: "priest",
    negrinho: "little black shepherd",
    estancieiro: "rancher",
    boto: "pink button",
    moca_ribeirinha: "riverside girl",
    lobisomem: "werewolf",
    compadre: "godfather",
    cuca: "Cuca",
    menino_cuca: "boy",
    joao_bobo: "João Bobo",
    valentao: "bully",
    pisadeira: "treadmill",
    dorminhoco: "sleepyhead",
    vigario: "vicar",
    mula_padre: "mule",
    cobra_grande: "big snake",
    pescador_cobra: "fisherman",
    naca: "Naiá",
    lua: "moon",
    gato_botas: "puss in boots",
    moleiro: "miller",
    rei_gato: "king",
    polegar: "Little Thumb",
    ogro: "ogre",
    pai_polegar: "father",
    joao_feijao: "John",
    gigante_feijao: "giant",
    vaca_leiteira: "cow",
    branca_rosa: "White",
    rosa_vermelha: "Pink",
    urso_encantado: "bear",
    anao_ranzinza: "dwarf",
    rei_sapo: "frog",
    princesa_sapo: "princess",
    rei_sapo_pai: "king",
    simplorio: "Simpleton",
    ganso_ouro: "magical golden goose",
    princesa_ganso: "princess",
    burro: "donkey",
    cao_bremen: "Bremen town dog",
    gato_bremen: "cat",
    galo_bremen: "cock",
    principe_feliz: "happy prince",
    andorinha: "swallow",
    soldadinho: "tin soldier",
    pequena_sereia: "little mermaid",
    principe_sereia: "the mermaid's prince",
    bruxa_do_mar: "sea witch",
    principe_abada: "the Abadá story prince",
    fada_abada: "fairy",
    galinha_ouro: "chicken",
    campones_ganancioso: "peasant",
    lebre: "hare",
    raposa_corvo: "fox",
    leao_ratinho: "lion",
    ratinho: "little mouse",
    cigarra: "cicada",
    pastor: "shepherd",
    lobo_pastor: "wolf",
    ovelhas: "flock of sheep",
    abeto: "fir",
    pardais: "sparrow",
    rato_cidade: "city mouse",
    rato_campo: "field mouse",
    cegonha: "stork",
    raposa_cegonha: "fox",
    avarento: "miser",
    arvore_generosa: "tree",
    menino_arvore: "boy",
    bruxa_caldeirao: "witch",
    gato_bruxa: "witch's cat",
    cavaleiro_dragao: "knight",
    princesa_dragao: "princess",
    unicornio_floresta: "unicorn",
    donzela: "maiden",
    artur: "King Arthur",
    merlin: "Merlin",
    excalibur: "Excalibur",
    cavaleiro_tavola: "knight",
    robin: "Robin Hood",
    frei_tuck: "Friar Tuck",
    xerife: "sheriff of Nottingham",
    guilherme_tell: "William Tell",
    filho_tell: "son",
    barba_azul: "Bluebeard",
    irma_curiosa: "sister",
    gata_borralheira: "cinderella cat",
    principe_gata: "the cat princess's prince",
    bela_norte: "Bela do Norte",
    urso_norte: "northern polar bear",
    vendedora: "match girl",
    avo_vendedora: "Match Girl's grandmother",
    elisa: "Elisa",
    cisnes_elisa: "swan",
    rainha_madrasta: "evil queen",
    princesa_ervilha: "princess",
    rainha_ervilha: "queen",
    principe_ervilha: "the pea princess's prince",
    imperador: "emperor",
    alfaiate: "tailor",
    rouxinol: "nightingale",
    imperador_rouxinol: "emperor",
    pescador_rouxinol: "fisherman",
    sabio: "wise",
    sombra: "shadow",
    comerciante: "flying chest merchant",
    princesa_bau: "princess",
    principe_guardador: "the guardian prince",
    princesa_guardadora: "princess",
    menina_pao: "bread-stepping girl",
    bruxa_lama: "mud witch",
    homem_de_neve: "snow man",
    cachorro_quintal: "yard dog",
    fosforo: "phosphorus",
    linho: "linen",
    menina_linho: "linen girl",
    sabio_anel: "wise",
    rei_anel: "king",
    viajante: "traveler",
    cavalo_voador: "horse",
    pescador_genio: "fisherman",
    genio_garrafa: "genius",
    principe_sonho: "the dream prince",
    dervixe: "dervish",
    scheherazade: "Scheherazade",
    xeriar: "Xeriar",
    irma_dunyazade: "Dunyazade",
    jovem_tapete: "young",
    mercador_genio: "merchant and genie",
    genio_mercador: "genius",
    principe_bronze: "the bronze prince",
    cavalo_bronze: "bronze horse",
    principe_gazela: "the gazelle prince",
    irmao_um: "brother",
    irmao_dois: "brother",
    dragao_irmaos: "dragon",
    princesa_serpente: "snake princess",
    jardineiro: "gardener",
    princesa_papagaio: "princess",
    arvore_passaros: "tree",
    passaro_azul: "blue bird",
    peixe_ouro: "gold fish",
    velho_pescador: "old fisherman",
    velha_ambiciosa: "old",
    odete: "Odette",
    principe_siegfried: "Prince Siegfried",
    feiticeiro_cisne: "sorcerer",
    feiticeira_mar: "sorceress",
    marinheiro: "sailor",
    marujo: "deckhand",
    jim: "Jim",
    long_john: "Long John Silver",
    capitao_smolett: "captain",
    phileas: "Phileas Fogg",
    passepartout: "Passepartout",
    nemo: "Captain Nemo",
    ned_land: "Ned Land",
    nautilus: "Nautilus",
    jardineiro_ilha: "gardener",
    rei_sabio: "king",
    sabio_corte: "wise",
    moca_vento: "wind maiden",
    vento: "wind",
    pastor_nuvens: "shepherd",
    ovelha_nuvem: "cloud sheep",
    sonhador: "dreamy",
    fada_sonho: "fairy",
    arvore_falante: "talking tree",
    lenhador_arvore: "lumberjack",
    rainha_espelho: "queen",
    tamino: "Tamino",
    pamina: "Pamina",
    sarastro: "Sarastro",
    papageno: "Papageno",
    ladrao_caverna: "thief",
    genio_caverna: "genius",
    rainha_gelo: "ice queen",
    kay: "Kay",
    gerda: "Gerda",
    mary: "Mary",
    colin: "Colin",
    jardineiro_velho: "gardener",
    menina_lobo: "wolf girl",
    lobo_menina: "wolf",
    cacador_passaro: "bird hunter",
    passaro_dourado: "golden bird",
    princesa_mar: "princess of the sea",
    rei_mar: "king of the sea",
    urso_menino: "bear",
    menino_urso: "boy",
    rei_girafa: "king",
    sabio_indiano: "wise",
    tartaruga_macaco: "turtle",
    macaco_tartaruga: "monkey",
    onca_saci: "Saci's jaguar",
    saci_onca: "Saci",
    caboclo: "caboclo",
    curupira_mata: "Curupira",
  },
  objeto: {
    lanterna: "lantern",
    chave: "key",
    cadeado: "padlock",
    martelo: "hammer",
    serrote: "handsaw",
    tesoura: "scissors",
    agulha: "needle and thread",
    panela: "pot",
    frigideira: "frying pan",
    xicara_id: "cup",
    garrafa: "bottle",
    copo: "glass of water",
    sorvete: "ice cream",
    pizza: "pizza",
    hamburguer: "hamburger",
    pipoca: "popcorn",
    fruta: "fruit",
    morango: "strawberry",
    bolo_festa: "party cake",
    doce: "candy",
    chocolate: "chocolate",
    brinquedo: "toy",
    quebra_cabeca: "jigsaw puzzle",
    dado: "die",
    carta: "playing card",
    violao: "guitar",
    flauta: "flute",
    tambor: "drum",
    bandeira: "flag",
    dinheiro: "money",
    medalha: "medal",
    fogo: "campfire",
    onibus: "bus",
    caminhao: "truck",
    trem: "train",
    metro: "subway",
    ambulancia: "ambulance",
    carro_policia: "police car",
    caminhao_bombeiro: "fire truck",
    trator: "tractor",
    moto: "motorcycle",
    aviao: "airplane",
    helicoptero: "helicopter",
    navio: "ship",
    submarino: "submarine",
    jetski: "jet ski",
    canoa: "canoe",
    escavadeira: "excavator",
    guindaste: "crane",
    roda_gigante: "Ferris wheel",
    montanha_russa: "roller coaster",
    carrossel: "carousel",
    tenda: "tent",
    farol: "lighthouse",
    moinho: "windmill",
    fonte: "fountain",
    ponte: "bridge",
    muro: "wall",
    piscina: "swimming pool",
    hospital: "hospital",
    mercado: "market",
    parque: "park",
    orquidea: "orchid",
    samambaia: "fern",
    girassol: "sunflower",
    cravo: "carnation",
    bromelia: "bromeliad",
    trevo: "clover",
    cogumelo_venenoso: "poisonous mushroom",
    casca_de_banana: "banana peel",
    cachoeira: "waterfall",
    rio: "river",
    lago: "lake",
    ilha: "island",
    caverna: "cave",
    vulcao: "volcano",
    montanha: "mountain",
    planeta: "planet",
    sol: "sun",
    lua_cheia: "moon",
    estrela: "star",
    cometa: "comet",
    fossil: "fossil",
    folha_seca: "dry leaf",
    semente: "flower seed",
    raiz: "root",
    pedra_preciosa: "gemstone",
    argila: "clay",
    camiseta: "T-shirt",
    calca_jeans: "jeans",
    vestido: "dress",
    saia: "skirt",
    meia: "sock",
    luva: "glove",
    cachecol: "scarf",
    gorro: "beanie",
    bota: "boot",
    sandalia: "sandal",
    cinto: "belt",
    gravata: "tie",
    jaqueta: "jacket",
    pijama: "pajamas",
    coroa: "crown",
    tiara: "tiara",
    bolsa: "bag",
    carteira: "wallet",
    guarda_roupa: "wardrobe",
    tapete: "carpet",
    cobertor: "blanket",
    almofada: "cushion",
    sofa: "sofa",
    poltrona: "armchair",
    mesa: "table",
    cadeira: "chair",
    geladeira: "refrigerator",
    microondas: "microwave",
    liquidificador: "blender",
    aspirador: "vacuum cleaner",
    chuveiro: "shower",
    espelho: "mirror",
    cortina: "curtain",
    abajur: "lampshade",
    vela: "candle",
    toalha: "towel",
    vassoura: "broom",
    balde_limpeza: "cleaning bucket",
    prato: "dish",
    garfo: "fork",
    faca: "knife",
    colher: "spoon",
    bule: "teapot",
    chaleira: "kettle",
    copo_de_suco: "glass of juice",
    refrigerante: "soda",
    leite: "milk",
    queijo: "cheese",
    ovo: "egg",
    arroz: "rice",
    feijao: "beans",
    macarrao: "pasta",
    salada: "salad",
    tomate: "tomato",
    cebola: "onion",
    alho: "garlic",
    abacaxi: "pineapple",
    manga: "mango",
    coco: "coconut",
    torta: "pie",
    pudim: "pudding",
    acai: "açaí berry",
    pao_de_queijo: "cheese bread",
    coxinha: "coxinha",
    drone: "drone",
    tablet: "tablet",
    fone: "headphone",
    videogame: "video game",
    controle: "control",
    impressora: "printer",
    roteador: "router",
    calculadora: "calculator",
    microscopio: "microscope",
    telescopio: "telescope",
    termometro: "thermometer",
    balanca: "scale",
    painel_solar: "solar panel",
    bateria: "battery",
    furadeira: "drill",
    chave_de_fenda: "screwdriver",
    alicate: "pliers",
    parafuso: "screw",
    trena: "tape measure",
    regador: "watering can",
    peneira: "sieve",
    funil: "funnel",
    bambole: "hula hoop",
    pipa: "kite",
    ioio: "yo-yo",
    peao: "spinning top",
    corda: "rope",
    raquete: "racket",
    rede: "network",
    gol: "goal",
    apito: "whistle",
    uniforme: "uniform",
    bola_de_volei: "volleyball ball",
    bola_de_gude: "marble",
    jogo_de_tabuleiro: "board game",
    xadrez: "chess",
    castelo_de_areia: "sand castle",
    pipa_de_papel: "paper kite",
    boia: "buoy",
    mochila_escolar: "school backpack",
    igreja: "church",
    padaria: "bakery",
    farmacia: "pharmacy",
    biblioteca: "library",
    cinema: "cinema",
    teatro: "theater",
    museu: "museum",
    zoologico: "zoo",
    estadio: "stadium",
    hotel: "hotel",
    restaurante: "restaurant",
    aeroporto: "airport",
    estacao: "station",
    tunel: "tunnel",
    brigadeiro: "brigadeiro",
    beijinho: "kiss",
    bolo_cenoura: "carrot cake",
    pastel: "pastel",
    empada: "savory hand pie",
    pao_de_mel: "honey bread",
    wafer: "wafer",
    milkshake: "milkshake",
    vitamina: "fruit smoothie",
    cha_gelado: "iced tea",
    agua_de_coco: "coconut water",
    limonada: "lemonade",
    iogurte: "yogurt",
    requeijao: "cottage cheese",
    manteiga: "butter",
    presunto: "ham",
    salame: "salami",
    salsicha: "sausage",
    batata_frita: "French fries",
    pure: "mashed potatoes",
    polenta: "polenta",
    cuscuz: "couscous",
    tapioca: "tapioca",
    pamonha: "tamale",
    canjica: "hominy",
    quindim: "quindim",
    doce_de_leite: "sweet milk",
    goiabada: "guava paste",
    pacoca: "Brazilian peanut candy",
    pe_de_moleque: "kid's foot",
    amendoim: "peanut",
    castanha: "chestnut",
    nozes: "nuts",
    uva: "grape",
    pera: "pear",
    pessego: "peach",
    ameixa: "plum",
    cereja: "cherry",
    kiwi: "kiwi",
    melao: "melon",
    framboesa: "raspberry",
    amora: "blackberry",
    jabuticaba: "jabuticaba",
    goiaba: "guava",
    caqui: "persimmon",
    maracuja: "passion fruit",
    limao: "lemon",
    tangerina: "tangerine",
    abacate: "avocado",
    milho: "corn",
    ervilha: "pea",
    brocolis: "broccoli",
    couve: "collard greens",
    repolho: "cabbage",
    beterraba_doce: "sweet beet",
    mandioca: "cassava",
    batata_doce: "sweet potato",
    abobrinha: "zucchini",
    pepino: "cucumber",
    pimentao: "bell pepper",
    pimenta: "pepper",
    alface: "lettuce",
    espinafre: "spinach",
    sopa: "soup",
    omelete: "omelet",
    pipoca_doce: "sweet popcorn",
    churros: "churros",
    sonho: "bakery dream",
    rosquinha: "donut",
    lanca: "spear",
    punhal: "stiletto",
    adaga: "dagger",
    katana: "katana",
    sabre: "saber",
    alabarda: "halberd",
    clava: "club",
    bordao: "catchphrase",
    chicote: "whip",
    bumerangue: "boomerang",
    estilingue: "slingshot",
    zarabatana: "blowgun",
    dardo: "javelin",
    canhao: "cannon",
    catapulta: "catapult",
    mangual: "flail",
    florete: "foil",
    nunchaku: "nunchaku",
    pistola_agua: "water gun",
    revolver_brinquedo: "toy revolver",
    espada_brinquedo: "toy sword",
    sabre_luz: "lightsaber",
    cajado_magico: "magic staff",
    varinha: "magic wand",
    escudo_madeira: "wooden shield",
    armadura_cavaleiro: "knight armor",
    capacete_cavaleiro: "knight helmet",
    arco_brinquedo: "toy bow",
    espada_papelao: "cardboard sword",
    enxada: "hoe",
    foice: "scythe",
    ancinho: "rake",
    plaina: "planer",
    formao: "chisel",
    lixadeira: "sander",
    esmerilhadeira: "grinder",
    soldador: "welder",
    torno: "lathe",
    macaco_hidraulico: "hydraulic jack",
    chave_inglesa: "wrench",
    soquete: "wrench socket",
    nivel: "level",
    prumo: "plumb",
    esquadro: "square",
    compasso: "measure",
    serra_circular: "circular saw",
    betoneira: "concrete mixer",
    picareta_ferro: "iron pickaxe",
    pe_de_cabra: "crowbar",
    carrinho_mao: "wheelbarrow",
    escada_metal: "metal ladder",
    rodo: "squeegee",
    escova: "brush",
    sabao: "soap",
    detergente: "detergent",
    desinfetante: "disinfectant",
    balde_tinta: "paint bucket",
    rolo_pintura: "paint roller",
    pincel_pintura: "paint brush",
    fita_isolante: "electrical tape",
    extensao: "electrical extension",
    piano: "piano",
    teclado_musical: "musical keyboard",
    saxofone: "saxophone",
    trompete: "trumpet",
    trombone: "trombone",
    tuba: "tuba",
    clarinete: "clarinet",
    harpa: "harp",
    acordeao: "accordion",
    banjo: "banjo",
    ukulele: "ukulele",
    berimbau: "berimbau",
    cuica: "cuíca drum",
    xilofone: "xylophone",
    triangulo: "triangle",
    microfone: "microphone",
    tinta_guache: "gouache paint",
    cavalete: "easel",
    giz_de_cera: "crayon",
    carimbo: "stamp",
    lego: "Lego",
    boneca: "doll",
    carrinho_brinquedo: "toy car",
    trenzinho_brinquedo: "toy train",
    robo_brinquedo: "toy robot",
    fantoche: "puppet",
    bolha_sabao: "soap bubble",
    domino: "dominoes",
    dama: "checkers game",
    taco: "wooden bat",
    triciclo: "tricycle",
    patinete_eletrico: "electric scooter",
    bola_ping_pong: "ping pong ball",
    raquete_ping_pong: "ping pong racket",
    golpe_de_vista: "tic tac toe",
    amarelinha: "hopscotch",
    piao_brinquedo: "toy spinning top",
    corda_pular: "skipping rope",
    bexiga_agua: "water bladder",
    coleira: "collar",
    aquario: "aquarium",
    gaiola: "cage",
    casa_de_boneca: "doll house",
    carrinho_de_bebe: "baby stroller",
    balanco: "balance",
    gangorra: "seesaw",
    quadro: "frame",
    lampada: "lamp",
    tomada: "electrical outlet",
    cabide: "hanger",
    gaveta: "drawer",
    escrivaninha: "desk",
    persiana: "shutter",
    varal: "clothesline",
    pregador: "clothes peg",
    ferro_passar: "clothes iron",
    maquina_lavar: "washing machine",
    secadora: "dryer",
    pia: "sink",
    vaso_sanitario: "toilet",
    banheira: "bathtub",
    lencol: "sheet",
    travesseiro: "pillow",
    abridor: "can opener",
    saca_rolha: "corkscrew",
    ralador: "grater",
    batedeira: "mixer",
    escorredor: "colander",
    tabua: "cutting board",
    cesto: "laundry basket",
    caixa_ferramentas: "tool box",
    mc_bloco_grama: "Grass Block",
    mc_bloco_terra: "Earth Block",
    mc_bloco_pedra: "Stone Block",
    mc_bloco_areia: "Sand Block",
    mc_bloco_madeira: "Wood Block",
    mc_tronco: "Tree Trunk",
    mc_folhas: "Leaves",
    mc_carvao: "Coal",
    mc_ferro: "iron ingot",
    mc_ouro: "Gold",
    mc_diamante: "Diamond",
    mc_esmeralda: "Emerald",
    mc_redstone: "Redstone",
    mc_lapis: "Lapis Lazuli",
    mc_quartzo: "Quartz",
    mc_obsidiana: "Obsidian",
    mc_bedrock: "Bedrock",
    mc_netherrack: "Netherrack",
    mc_end_stone: "End Stone",
    mc_cristal_end: "End Crystal",
    mc_bloco_comando: "Command Block",
    mc_tocha: "Torch",
    mc_tocha_redstone: "Redstone Torch",
    mc_lanterna_mar: "Sea Lantern",
    mc_vidro: "Glass Block",
    mc_la: "Wool",
    mc_la_vermelha: "Red Wool",
    mc_la_azul: "Blue Wool",
    mc_tijolo: "Brick",
    mc_tijolo_nether: "Nether Brick",
    mc_concreto: "Concrete",
    mc_cimento: "Cement",
    mc_mesa_encantamento: "Enchantment Table",
    mc_bigorna: "Anvil",
    mc_forno: "Oven",
    mc_mesa_trabalho: "Work Table",
    mc_bau: "Minecraft chest",
    mc_bau_ender: "End Chest",
    mc_cama: "Bed",
    mc_porta: "Door",
    mc_cerca: "Fence",
    mc_escada: "Staircase",
    mc_placa: "Plate",
    mc_alavanca: "Lever",
    mc_botao: "Button",
    mc_pistao: "Piston",
    mc_repetidor: "Redstone Repeater",
    mc_trilho: "Trail",
    mc_vagao: "Wagon",
    mc_portal_nether: "Nether Portal",
    mc_portal_end: "End Portal",
    mc_cama_elastica: "Slime Block",
    mc_mel: "Honey Block",
    mc_colmeia: "Hive",
    mc_favo: "Honeycomb",
    mc_cogumelo_gigante: "Giant Mushroom",
    mc_cogumelo: "Minecraft mushroom",
    mc_cacto: "Cactus",
    mc_bambu: "Bamboo",
    mc_cana_acucar: "Sugar cane",
    mc_trigo: "Wheat",
    mc_cenoura_b: "Carrot",
    mc_batata: "Potato",
    mc_melancia: "Watermelon",
    mc_abobora: "Pumpkin",
    mc_fogueira: "Minecraft Bonfire",
    mc_areia_alma: "Sand of Souls",
    mc_magma: "Magma Block",
    mc_gelo: "Ice",
    mc_neve: "Snow",
    mc_nuvem: "Cloud",
    mc_agua: "Water",
    mc_lava: "Lava",
    mc_diamante_azul: "Diamond Ore",
    mc_ouro_nether: "Nether Gold Ore",
    mc_quartzo_nether: "Quartz Ore",
    mc_debris: "Ancient Debris",
    mc_netherita: "Netherite",
    mc_bandeira_branca: "White Banner",
    mc_barril: "Barrel",
    mc_defumador: "Smoker",
    mc_cartografia: "Cartography Table",
    mc_livro_receitas: "Smithing Table",
    mc_tear: "Loom",
    mc_pedra_lunar: "Moonstone",
    mc_bloco_esponja: "Sponge Block",
    mc_geleia: "Compact Ice Block",
    mc_bloco_de_neve: "Snow Block",
    mc_picareta: "Pickaxe",
    mc_pa: "Shovel",
    mc_machado: "axe",
    mc_espada: "Sword",
    mc_arco: "Bow",
    mc_flecha: "Arrow",
    mc_escudo: "Shield",
    mc_balde: "Bucket",
    mc_balde_lava: "Lava Bucket",
    mc_bussola: "Compass",
    mc_mapa: "Map",
    mc_relogio: "Minecraft Clock",
    mc_esmeralda_item: "Emerald Coin",
    mc_maca: "apple",
    mc_maca_dourada: "Golden Apple",
    mc_pao: "Bread",
    mc_bolo: "Minecraft cake",
    mc_biscoito: "cookie",
    mc_bife: "Steak",
    mc_peixe: "Minecraft Fish",
    mc_sopa_cogumelo: "mushroom stew",
    mc_pocao: "Potion",
    mc_pocao_cura: "healing potion",
    mc_pocao_velocidade: "Speed Potion",
    mc_frasco: "Glass Bottle",
    mc_pelagem: "Coat",
    mc_pena: "feather",
    mc_linha: "string",
    mc_seda: "Silk",
    mc_polvora: "Gunpowder",
    mc_osso: "Bone",
    mc_olho_aranha: "Spider's Eye",
    mc_perola_ender: "Ender Pearl",
    mc_olho_ender: "Eye of Ender",
    mc_barra_blaze: "Blaze Rod",
    mc_cristal_brilhante: "Blaze Powder",
    mc_estrela_nether: "Nether Star",
    mc_escama: "Dragon Scale",
    mc_elytra: "Elytra",
    mc_fogos: "Fireworks",
    mc_semente: "Seeds",
    mc_semente_melancia: "Watermelon Seed",
    mc_caneta_tinta: "Ink Sac",
    mc_livro: "Minecraft Book",
    mc_livro_encantado: "Enchanted Book",
    mc_mapa_tesouro: "Treasure Map",
    mc_disco: "Music Disc",
    mc_jukebox: "Jukebox",
    mc_fogao: "Stove",
    mc_brilho_tinta: "Glow Ink Sac",
    mc_placa_pressao: "Pressure Plate",
    mc_armadura_ferro: "Iron Armor",
    mc_capacete_diamante: "Diamond Helmet",
    mc_botas: "Boots",
    mc_peitoral: "chestplate",
    mc_calca: "Armor Pants",
    mc_ocarina: "Minecraft Note Block",
    mc_ampulheta: "Valley Soul Sand",
    mc_deepslate: "Slate",
    mc_tuff: "Tuff",
    mc_calcite: "Calcite",
    mc_ametista: "Amethyst Block",
    mc_musgo: "Moss Block",
    mc_lama: "Minecraft mud",
    mc_tijolo_lama: "Mud Brick",
    mc_cerejeira: "Cherry Wood",
    mc_mangue: "Mangrove Wood",
    mc_bambu_bloco: "Bamboo Block",
    mc_cobre: "Copper Block",
    mc_cobre_oxidado: "Oxidized Copper",
    mc_vidro_colorido: "Colored Glass",
    mc_terracota: "Terracotta",
    mc_purpur: "Purpur Block",
    mc_prismarinho: "prismarine",
    mc_osso_bloco: "Bone Block",
    mc_fardo: "Hay Bale",
    mc_estante: "Bookshelf",
    mc_estante_leitura: "Reading Banner",
    mc_composteira: "Composter",
    mc_caldeirao: "Cauldron",
    mc_suporte_pocao: "Potions Support",
    mc_farol: "beacon",
    mc_conduto: "Conduit",
    mc_pedra_ima: "Lodestone",
    mc_ancora: "Respawn Anchor",
    mc_para_raios: "lightning rod",
    mc_andaime: "Scaffolding",
    mc_corrente: "chain",
    mc_grades: "Iron Railings",
    mc_alon_brilho: "Glossy Frosted Glass",
    mc_carpete_musgo: "Moss Carpet",
    mc_pedregulho_musgo: "Boulder with Moss",
    mc_tijolo_pedra: "Stone Brick",
    mc_arenito: "Sandstone",
    mc_cascalho: "Gravel",
    mc_argila_bloco: "Clay Block",
    mc_vaso: "Decorated Vase",
    mc_floreira: "Flower box",
    mc_azaleia: "Azalea",
    mc_raiz_mangue: "Mangrove Root",
    mc_flor_vermelha: "Poppy",
    mc_flor_amarela: "Dandelion",
    mc_flor_azul: "Cornflower",
    mc_flor_rosa: "Pink Tulip",
    mc_girassol_mc: "Minecraft Sunflower",
    mc_lirio: "Lily of the Valley",
    mc_orquidea_mc: "Blue Orchid",
    mc_cogumelo_marrom: "Brown Mushroom",
    mc_cogumelo_vermelho: "Red Mushroom",
    mc_alga: "Seaweed",
    mc_coral: "Coral",
    mc_esponja_molhada: "Wet Sponge",
    mc_bloco_mel_abelha: "Full Honeycomb",
    mc_cogumelo_gigante_marrom: "Giant Brown Mushroom",
    mc_chamine: "Brick Chimney",
    mc_vidro_janela: "Glass Window",
    mc_porta_ferro: "Iron Door",
    mc_alcapao: "Trapdoor",
    mc_cerca_portao: "Fence Gate",
    mc_ponte_madeira: "Wooden Bridge",
    mc_escada_pedra: "Stone Staircase",
    mc_laje: "Slab",
    mc_muro_pedra: "Stone Wall",
    mc_cerca_ferro: "Iron Fence",
    mc_redstone_lampada: "Redstone Lamp",
    mc_observador: "Observer",
    mc_dispenser: "Ejector",
    mc_hopper: "Item Funnel",
    mc_placa_comando: "Control Board",
    mc_portal_cidade: "Ancient City Portal",
    mc_cidade_antiga: "Ancient City",
    mc_mansao: "Forest Mansion",
    mc_stronghold: "Underground Fortress",
    mc_fortaleza_nether: "Nether Fortress",
    mc_bastiao: "Bastion",
    mc_mina: "Abandoned Mine",
    mc_monumento: "Ocean Monument",
    mc_cidade_end: "End City",
    mc_vila: "Village",
    mc_acampamento_saqueador: "Marauder Camp",
    mc_navio_pirata_mc: "End Ship",
    mc_portal_deserto: "Desert Well",
    mc_tridente: "Trident",
    mc_besta: "Minecraft crossbow",
    mc_maca_guerra: "Heavy Mace",
    mc_totem: "Totem of Immortality",
    mc_chifre_cabra: "Goat Horn",
    mc_luneta: "Spyglass",
    mc_bussola_recuperacao: "Recovery Compass",
    mc_fragmento_eco: "Echo Fragment",
    mc_lasca_ametista: "Amethyst Splinter",
    mc_pincel: "paintbrush",
    mc_embrulho: "Wrapping",
    mc_moldura: "Item Frame",
    mc_suporte_armadura: "Armor Support",
    mc_etiqueta: "Etiquette",
    mc_sela: "Saddle",
    mc_laco: "Lace",
    mc_sino: "Bell",
    mc_pocao_arremesso: "Throwing Potion",
    mc_pocao_lingering: "Lingering Potion",
    mc_bafo_dragao: "Dragon's Breath",
    mc_lagrima_ghast: "Ghast's Tear",
    mc_membrana: "Phantom Membrane",
    mc_pe_coelho: "Rabbit's Foot",
    mc_casco_tartaruga: "Turtle Shell",
    mc_escama_tartaruga: "Turtle Scale",
    mc_concha_nautilo: "Nautilus Shell",
    mc_coracao_mar: "Heart of the Sea",
    mc_fragmento_prismarinho: "Prismarine Fragment",
    mc_cristais_prismarinho: "Prismarine Crystals",
    mc_fruta_chorus: "Choir Fruit",
    mc_fruta_estourada: "Burst Choir Fruit",
    mc_beterraba: "Beetroot",
    mc_sopa_beterraba: "Beetroot Soup",
    mc_ensopado_coelho: "Rabbit Stew",
    mc_torta_abobora: "Pumpkin Pie",
    mc_batata_assada: "Baked Potato",
    mc_cenoura_dourada: "Golden Carrot",
    mc_melancia_brilhante: "Bright Watermelon",
    mc_mel_botija: "Honey Bottle",
    mc_balde_leite: "Milk Bucket",
    mc_balde_peixe: "Bucket with Fish",
    mc_balde_axolote: "Bucket with Axolotl",
    mc_balde_neve: "Cute Snow Bucket",
    mc_ovo_gerador: "Summoning Egg",
    mc_bolas_neve: "Snowball",
    mc_ovo_galinha: "Chicken Egg",
    mc_maca_encantada: "Enchanted Apple",
    mc_peixe_assado: "Baked Fish",
    mc_frango_assado: "Roast Chicken",
    mc_carne_assada: "Roast Beef",
    mc_porco_assado: "Roast Chop",
    mc_biscoito_mar: "Sea Biscuit",
    mc_doce_mc: "Minecraft Candy",
    mc_picareta_ouro: "Golden Pickaxe",
    mc_espada_netherita: "Netherite Sword",
    casa_castelo_real: "Royal Castle with Towers",
    casa_fortaleza_pedra: "Stone Walled Fortress",
    casa_torre_mago: "Wizard's Spiral Tower",
    casa_toca_hobbit: "Hobbit Hole on the Hill",
    casa_arvore_elfica: "Elf Treehouse",
    casa_taverna_medieval: "Medieval Dragon Tavern",
    casa_ferraria_forja: "Smoking Forge Blacksmithing",
    casa_moinho_medieval: "Medieval Windmill",
    casa_catedral_gotica: "Cathedral with Colorful Stained Glass",
    casa_masmorra_pedra: "Secret Dungeon Entrance",
    casa_templo_runas: "Temple of Magical Runes",
    casa_cabana_bruxa: "Witch's Hut in the Swamp",
    casa_arena_coliseu: "Battle of Heroes Coliseum",
    casa_cidadela_imperial: "Walled Imperial Citadel",
    casa_mosteiro_montanha: "Monastery at Cume Nevado",
    casa_forte_cavaleiros: "Fort of the Order of Knights",
    casa_ponte_levadica: "Portico with Drawbridge",
    casa_mansao_lorde: "Lord's Noble Mansion",
    casa_observatorio_arcano: "Giant Telescope Observatory",
    casa_santuario_floresta: "Sacred Forest Sanctuary",
    casa_piramide_farao: "Great Pyramid of Giza",
    casa_templo_grego: "Greek Temple with White Columns",
    casa_oca_indigena: "Big Straw Hollow",
    casa_iglu_gelo: "Snow and Ice Block Igloo",
    casa_tenda_beduina: "Desert Nomad Tent",
    casa_cabana_troncos: "Rustic Log Cabin",
    casa_aldeia_viking: "Viking Longhouse",
    casa_villa_romana: "Roman Villa with Internal Courtyard",
    casa_pagode_oriental: "Oriental Seven-Storied Pagoda",
    casa_yurt_mongol: "Circular Yurt of the Steppes",
    casa_palafita_madeira: "Rio Stilt House",
    casa_caverna_rupestre: "Cave with Rock Paintings",
    casa_fortaleza_maia: "Mayan Step Pyramid",
    casa_templo_hindu: "Sacred Temple Carved in Rock",
    casa_casa_pedra_celta: "Celtic Round House",
    casa_castelo_samurai: "Samurai Feudal Castle",
    casa_caravanserai: "Caravan Inn",
    casa_torre_vigia_antiga: "Masonry Watch Tower",
    casa_farol_ancestral: "Pedra da Costa Lighthouse",
    casa_moinho_agua: "Mill with Large Water Wheel",
    casa_arranha_ceu: "Skyscraper with Helipad",
    casa_sobrado_urbano: "Modern Townhouse with Balcony",
    casa_mansao_moderna: "Luxury Mansion with Pool",
    casa_cafeteria_esquina: "Charming Neighborhood Cafeteria",
    casa_restaurante_bistro: "Bistro Restaurant with Awnings",
    casa_corpo_bombeiros: "Fire Station",
    casa_delegacia_policia: "Police Station with Siren",
    casa_hospital_geral: "Central Emergency Hospital",
    casa_escola_patio: "School with Courtyard and Flag",
    casa_biblioteca_alta: "Public Library with Bookshelves",
    casa_museu_historia: "Dinosaur Skeleton Museum",
    casa_teatro_municipal: "Municipal Theater with Big Stage",
    casa_cinema_multiplex: "Cinema with Illuminated Facade",
    casa_estacao_trem: "Central Railway Station",
    casa_aeroporto_terminal: "Airport Terminal with Tower",
    casa_hotel_resort: "Resort Hotel with Tropical Balconies",
    casa_shopping_center: "Shopping Center with Glass Dome",
    casa_ginasio_esportes: "Covered Sports Gym",
    casa_banco_central: "Bank with Steel Armored Safe",
    casa_estudio_gravacao: "Soundproof Music Studio",
    casa_celeiro_fazenda: "Red Barn with Silo",
    casa_sede_sitio: "Country House with Balcony and Fence",
    casa_chale_alpino: "Alpine Chalet with Pitched Roof",
    casa_bangalo_praia: "Bungalow over Turquoise Waters",
    casa_estufa_botanica: "Botanical Iron and Glass Greenhouse",
    casa_cabana_pescador: "Fisherman's Hut on the Pier",
    casa_refugio_floresta: "Hunter's Hideaway in the Woods",
    casa_rancho_montaria: "Horse Ranch with Stable",
    casa_vinicola_adega: "Winery with Underground Cellar",
    casa_farol_costeiro: "Coastal Lighthouse on the Rock",
    casa_moinho_graos: "Farm Grain Mill",
    casa_casa_praia_deck: "Beach House with Sunny Deck",
    casa_abrigo_esqui: "Mountain Shelter for Skiers",
    casa_mirante_arvore: "Ecological Viewpoint in Copas",
    casa_acampamento_trailers: "Camping Trailer with Awning",
    casa_apiario_colmeias: "Honey House with Bee Boxes",
    casa_oficina_pomar: "Orchard Tool Workshop",
    casa_casa_cha_zen: "Japanese Garden Tea House",
    casa_observatorio_cupula: "Astronomical Observatory with Dome",
    casa_posto_guarda_parque: "Forest Protection Post",
    casa_base_lunar_domo: "Pressurized Lunar Base",
    casa_estacao_orbital: "Ring Orbital Space Station",
    casa_cupula_subaquatica: "Underwater Glass Dome",
    casa_laboratorio_criogenia: "Advanced Cryogenic Laboratory",
    casa_bunker_antirradiacao: "Armored Underground Bunker",
    casa_cidade_flutuante: "Floating City Module",
    casa_nave_cargueira_solo: "Space Cargo Ship Inn",
    casa_fortaleza_cyberpunk: "Cyberpunk Building with Neon Screens",
    casa_templo_alienigena: "Biomechanical Alien Monolith",
    casa_colonia_marte_hex: "Martian Colony with Modules",
    casa_mc_vila_planicie: "Plain Villager's House",
    casa_mc_vila_deserto: "Desert Village Sandstone House",
    casa_mc_cabana_pantano: "Witch's Stake Hut",
    casa_mc_templo_selva: "Jungle Temple with Traps",
    casa_mc_piramide_deserto: "TNT Pyramid with Secret Room",
    casa_mc_mansao_floresta: "Dark Marauder's Mansion",
    casa_mc_fortaleza_nether: "Red Brick Nether Keep",
    casa_mc_bastiao_piglins: "Piglins' Bastion with Golden Treasure",
    casa_mc_cidade_end_torre: "End City High Tower",
    casa_mc_monumento_oceano: "Prismarinho Sea Monument",
    mkt_esteira_pedidos: "Order Conveyor",
    mkt_caixa_encomenda: "Sealed Order Package",
    mkt_etiqueta_frete: "Shipping Label Printer",
    mkt_caminhao_logistica: "Fast Delivery Truck",
    mkt_totem_marketplaces: "Mercado Livre and Shopee dashboard",
    mkt_selo_zero_comissao: "Zero Commissions Seal",
    mkt_balcao_loja: "Service Counter and Cashier",
    mkt_smartphone_desmontado: "Smartphone Open for Maintenance",
    mkt_termo_garantia_os: "90 Day Warranty Term and OS",
    mkt_lupa_tecnica: "Bench Technical Microscope",
    mkt_pdv_caixa: "POS Terminal and Machine",
    mkt_pilha_seminovos: "Pile of Pre-Owned Smartphones",
    mkt_servidor_rack: "DataSnap Server Rack",
    mkt_dashboard_holografico: "Holographic Telemetry Panel",
    mkt_raio_clickhouse: "Ultra-Fast Query Beam",
    mkt_ia_observabilidade: "Anomaly Detection AI",
    mkt_moeda_economia: "80% Cloud Savings Seal",
    mkt_notificacao_whatsapp: "WhatsApp Reminder Notification",
    mkt_selo_reducao_faltas: "98% Fewer Absences Seal",
    mkt_poltrona_espera: "Comfortable Reception Armchair",
    mkt_contrato_fechado: "Successful Signed Contract",
    mkt_grafico_crescimento: "Exponential Sales Chart",
    mkt_trofeu_sucesso: "Market Leadership Trophy",
    h_cesta_de_doces: "candy basket",
    h_capuz_vermelho: "red hood",
    h_casa_de_palha: "straw house",
    h_casa_de_madeira: "wooden house",
    h_casa_de_tijolo: "brick house",
    h_caldeirao: "cauldron",
    h_alface: "lettuce",
    h_abobora: "pumpkin",
    h_vestido_de_baile: "prom dress",
    h_maca_envenenada: "poisoned apple",
    h_espelho_magico: "magic mirror",
    h_casa_de_doces: "candy house",
    h_forno: "oven",
    h_gaiola: "cage",
    h_lago: "lake",
    h_espelho: "mirror",
    h_castelo_da_fera: "beast's castle",
    h_caverna_do_tesouro: "treasure cave",
    h_lampada_magica: "magic lamp",
    h_tapete_voador: "flying carpet",
    h_navio: "ship",
    h_bau_de_tesouro: "treasure chest",
    h_ilha: "island",
    h_gorro_vermelho: "red hat",
    h_arco_e_flecha: "bow and arrow",
    h_espelho_de_ouro: "gold mirror",
    h_fogo: "fire",
    h_vela: "candle",
    h_chapeu_branco: "white hat",
    h_lua_cheia: "full moon",
    h_fogueira: "bonfire",
    h_cama: "bed",
    h_mula: "mule",
    h_igreja: "church",
    h_rio: "river",
    h_canoa: "canoe",
    h_flor_na_agua: "flower in water",
    h_botas: "boots",
    h_chapeu_de_plumas: "feather hat",
    h_moinho: "mill",
    h_botas_de_sete_leguas: "seven league boots",
    h_galinha_dos_ovos_de_ouro: "goose that lays the golden eggs",
    h_harpa_magica: "magic harp",
    h_caverna: "cave",
    h_bola_de_ouro: "golden ball",
    h_coroa: "crown",
    h_ganso_dourado: "golden goose figure",
    h_machado: "axe",
    h_casa_dos_ladroes: "house of thieves",
    h_castelo_de_papel: "paper castle",
    h_lago_de_papel: "paper lake",
    h_punhal: "mermaid's dagger",
    h_ovo_de_ouro: "golden egg",
    h_faca: "knife",
    h_linha_de_chegada: "finish line",
    h_arvore: "tree",
    h_queijo: "cheese",
    h_rede: "network",
    h_violao: "guitar",
    h_ovelhas: "sheep flock",
    h_neve: "snow",
    h_arvore_de_natal: "christmas tree",
    h_mesa_posta: "table set",
    h_prato_raso: "shallow dish",
    h_tronco: "trunk",
    h_vassoura: "broom",
    h_pocao: "potion",
    h_lanca: "spear",
    h_espada: "sword",
    h_espada_na_pedra: "sword in the stone",
    h_chapeu_verde: "green hat",
    h_bolsa_de_moedas: "coin purse",
    h_besta: "William Tell's crossbow",
    h_maca: "litter",
    h_arco: "bow",
    h_chave_dourada: "golden key",
    h_vestido: "dress",
    h_lanterna: "flashlight",
    h_ervilha: "pea",
    h_gaiola_dourada: "golden cage",
    h_carta: "letter",
    h_bau_voador: "flying chest",
    h_polvora: "gunpowder",
    h_panela_magica: "magic pan",
    h_pao: "bread",
    h_linho: "linen",
    h_tear: "loom",
    h_garrafa_lacrada: "sealed bottle",
    h_garrafa: "bottle",
    h_rede_de_pesca: "fishing net",
    h_travesseiro: "pillow",
    h_mapa: "map",
    h_livro_de_historias: "story book",
    h_almofada: "cushion",
    h_tapete: "carpet",
    h_cavalo: "horse",
    h_alavanca: "lever",
    h_fonte: "source",
    h_espada_magica: "magic sword",
    h_mapa_do_tesouro: "treasure map",
    h_bau: "chest",
    h_papagaio: "parrot",
    h_trem: "train",
    h_relogio: "clock",
    h_submarino: "submarine",
    h_colmeia: "hive",
    h_nuvem: "cloud",
    h_estrela: "star",
    h_folhas: "leaves",
    h_flauta: "flute",
    h_sino: "bell",
    h_tocha: "torch",
    h_espelho_quebrado: "broken mirror",
    h_chave_do_jardim: "garden key",
    h_pa: "shovel",
    h_flecha: "arrow",
    h_coroa_de_coral: "coral crown",
    h_tridente: "trident",
    h_mel: "honey",
    h_fruta: "fruit",
  },
};
export const rotuloCatalogoEn = (item) => item.rotulo_en || ROTULOS_CATALOGO_EN[item.id] || ROTULOS_CATEGORIA_EN[item.tipo]?.[item.id] || null;
export const nomeExibicao = (item) => rotuloCatalogoEn(item) || item.nome;

const semAcento = (s) => String(s).toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');
const palavras = (t) => (String(t).match(/[\p{L}\p{N}]+/gu) || []).length;
const ease = (k) => (k < 0.5 ? 2 * k * k : 1 - Math.pow(-2 * k + 2, 2) / 2);

// ---------- Scene lighting: a color matrix (feColorMatrix) that darkens, warms, or cools the world ----------
const LUZ_HORA = {
  ceu: { amanhecer: { t: [1.0, 0.88, 0.9], s: 0.95, o: [0.035, 0.01, 0.04] }, dia: { t: [1, 1, 1], s: 1, o: [0, 0, 0] }, entardecer: { t: [1.03, 0.8, 0.66], s: 1.05, o: [0.03, 0, 0] }, noite: { t: [0.42, 0.5, 0.8], s: 0.62, o: [0, 0.012, 0.05] } },
  interior: { amanhecer: { t: [1, 0.94, 0.92], s: 0.97, o: [0.02, 0.01, 0.02] }, dia: { t: [1, 1, 1], s: 1, o: [0, 0, 0] }, entardecer: { t: [1, 0.88, 0.78], s: 1, o: [0.02, 0, 0] }, noite: { t: [0.8, 0.7, 0.62], s: 0.85, o: [0.02, 0.01, 0] } },
  espaco: { amanhecer: { t: [0.94, 0.93, 1], s: 1, o: [0, 0, 0.02] }, dia: { t: [0.94, 0.93, 1], s: 1, o: [0, 0, 0.02] }, entardecer: { t: [0.94, 0.93, 1], s: 1, o: [0, 0, 0.02] }, noite: { t: [0.94, 0.93, 1], s: 1, o: [0, 0, 0.02] } },
  agua: { amanhecer: { t: [0.86, 0.94, 1.02], s: 0.95, o: [0.01, 0.02, 0.05] }, dia: { t: [0.84, 0.98, 1.06], s: 0.96, o: [0, 0.02, 0.05] }, entardecer: { t: [0.8, 0.84, 0.98], s: 0.95, o: [0.02, 0.01, 0.04] }, noite: { t: [0.36, 0.5, 0.78], s: 0.7, o: [0, 0.02, 0.06] } },
};
const LUZ_CLIMA = { nublado: { t: 0.86, s: 0.85 }, chuva: { t: 0.78, s: 0.8 }, tempestade: { t: 0.64, s: 0.75 }, neve: { t: [0.97, 0.99, 1.05], s: 0.95 }, arco_iris: { s: 1.08 } };
const LUZ_HUMOR = { alegre: { t: [1.03, 1.01, 0.97], s: 1.1 }, suspense: { t: [0.86, 0.82, 0.96], s: 0.86 }, triste: { t: [0.93, 0.95, 1.02], s: 0.6 }, engracado: { s: 1.18 }, calmo: { s: 0.95, o: [0.01, 0.012, 0.02] } };
function matrizLuz({ hora, clima, humor, modo }) {
  const b = (LUZ_HORA[modo] || LUZ_HORA.ceu)[hora] || LUZ_HORA.ceu.dia;
  let t = b.t.slice(), s = b.s, o = b.o.slice();
  for (const x of [modo === 'ceu' ? LUZ_CLIMA[clima] : null, LUZ_HUMOR[humor]]) {
    if (!x) continue;
    if (x.t != null) t = t.map((v, i) => v * (Array.isArray(x.t) ? x.t[i] : x.t));
    if (x.s != null) s *= x.s;
    if (x.o) o = o.map((v, i) => v + x.o[i]);
  }
  const lr = 0.2126, lg = 0.7152, lb = 0.0722, sr = (1 - s) * lr, sg = (1 - s) * lg, sb = (1 - s) * lb;
  const rows = [[sr + s, sg, sb], [sr, sg + s, sb], [sr, sg, sb + s]];
  const v = [];
  rows.forEach((r, i) => v.push(r[0] * t[i], r[1] * t[i], r[2] * t[i], 0, o[i]));
  v.push(0, 0, 0, 1, 0);
  return v;
}

export async function montar(api) {
  const { area, spec, ui, som } = api;
  const { el, sleep } = ui;
  const reduz = !!ui.reduzMovimento;
  const L = spec.limiar;
  let modoMinecraft = false, modoEstudio = false, formatoEstudio = '16:9', presetAtual = 'livre';
  const CAT = Object.fromEntries(spec.catalogo.map((c) => [c.id, c]));
  const classeAcao = Object.fromEntries(spec.acoes.map((a) => [a.id, a.classeCss || `ac-${a.id}`]));
  const familiaAcao = Object.fromEntries(spec.acoes.filter((a) => a.familia).map((a) => [a.id, `familia-${a.familia}`]));
  const nomeAcao = Object.fromEntries(spec.acoes.map((a) => [a.id, a.nome]));
  const LUG = Object.fromEntries(spec.lugares.map((x) => [x.id, x]));
  const HOR = Object.fromEntries(spec.horas.map((x) => [x.id, x]));
  const CLI = Object.fromEntries(spec.climas.map((x) => [x.id, x]));
  const HUM = Object.fromEntries(spec.humores.map((x) => [x.id, x]));
  const ACAO_POR_ID = Object.fromEntries(spec.acoes.map((acao) => [acao.id, acao]));
  const EXPRESSAO_POR_ID = Object.fromEntries((spec.expressoes || []).map((expressao) => [expressao.id, expressao]));
  const perguntar = api.ultima();
  const u = (arq) => api.url('assets/' + arq);

  // ---------- state ----------
  const cena = { lugar: null, hora: 'dia', clima: 'limpo', humor: 'calmo' };
  let casaAtual = null, estadoCasa = { interior: false, portaAberta: false };
  const atores = new Map();          // id → on-stage actor
  let ordem = 0, textoAplicado = '', emVoo = 0, historiaDaDemo = false, papelAberto = true;
  let vis = { x0: 0, x1: MUNDO_L, y0: 0, s: 1 };

  // ---------- screen ----------
  const raiz = el('div', { class: 'cn' });
  const defs = el('div', { class: 'cn-defs', 'aria-hidden': 'true', html: `<svg width="0" height="0" style="position:absolute"><defs>${DEFS}<filter id="cn-luz" x="0" y="0" width="100%" height="100%" color-interpolation-filters="sRGB"><feColorMatrix type="matrix" values="1 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 1 0"/></filter><filter id="cn-luz-a" x="-20%" y="-20%" width="140%" height="140%" color-interpolation-filters="sRGB"><feColorMatrix type="matrix" values="1 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 1 0"/></filter></defs></svg>` });
  const [feLuz, feLuzA] = defs.querySelectorAll('feColorMatrix');
  // Characters receive only part of the time-of-day lighting, so they remain visible at night.
  const ID = [1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0];
  const pintarLuz = (v) => { feLuz.setAttribute('values', v.map((x) => x.toFixed(4)).join(' ')); feLuzA.setAttribute('values', v.map((x, i) => (ID[i] + (x - ID[i]) * 0.55).toFixed(4)).join(' ')); };

  // Sky layers for each time of day blend smoothly with space, water, the sun, moon, stars, clouds, rainbows, and auroras.
  const estrelas = Array.from({ length: 80 }, (_, i) => `<i style="left:${(i * 37.3) % 100}%;top:${(i * 23.7) % 62}%;--d:${(1.4 + (i % 7) * 0.45).toFixed(2)}s;--t:${(1 + (i % 3)) * 1.2}px;animation-delay:-${(i % 9) * 0.5}s"></i>`).join('');
  // Each cloud crosses the whole sky; staggered negative delays spread all five along the route.
  const nuvens = [[9, 1, 92, 0.12], [4, 0.8, 120, 0.38], [13, 1.2, 104, 0.62], [6, 0.9, 136, 0.86], [19, 0.7, 150, 0.5]].map(([y, k, d, f]) => `<img class="cn-nuvem" src="${u('ceu-nuvem.png')}" alt="" style="top:${y}%;--k:${k};--d:${d}s;animation-delay:-${(d * f).toFixed(1)}s">`).join('');
  const ceu = el('div', { class: 'cn-ceu', 'aria-hidden': 'true', html:
    `<div class="cn-ceu-h h-amanhecer"></div><div class="cn-ceu-h h-dia"></div><div class="cn-ceu-h h-entardecer"></div><div class="cn-ceu-h h-noite"></div>`
    + `<div class="cn-ceu-esp"></div><div class="cn-ceu-agua"><i></i><i></i><i></i></div><div class="cn-ceu-cinza"></div>`
    + `<div class="cn-estrelas">${estrelas}</div>`
    + `<div class="cn-aurora"><i></i><i></i></div>`
    + `<svg class="cn-arco" viewBox="0 0 400 200" aria-hidden="true">${['#ff5f6d', '#ffa94d', '#ffe066', '#69db7c', '#4dabf7', '#748ffc', '#b197fc'].map((c, i) => `<path d="M${20 + i * 9} 200 A${180 - i * 9} ${180 - i * 9} 0 0 1 ${380 - i * 9} 200" fill="none" stroke="${c}" stroke-width="9.5" stroke-opacity=".85"/>`).join('')}</svg>`
    + `<div class="cn-sol"><img src="${u('ceu-sol.png')}" alt=""></div><div class="cn-lua"><img src="${u('ceu-lua.png')}" alt=""></div>`
    + `<div class="cn-nuvens">${nuvens}</div>` });

  // The world uses three equally scaled layers: the scene with time-of-day lighting, night lights without darkening,
  // and foreground characters with time-of-day lighting, so a lit window never covers anyone.
  const mundo = el('div', { class: 'cn-mundo cn-mundo-cenario', 'aria-hidden': 'true' });
  const mundoLuz = el('div', { class: 'cn-mundo cn-mundo-luz', 'aria-hidden': 'true' });
  const mundoAtores = el('div', { class: 'cn-mundo cn-mundo-atores' });
  const MUNDOS = [mundo, mundoLuz, mundoAtores];
  const neveChao = el('div', { class: 'cn-neve-chao', 'aria-hidden': 'true', html: `<svg viewBox="-200 0 2000 260" preserveAspectRatio="none"><path d="M-200 18 C0 0 200 26 400 12 C600 -2 800 24 1000 10 C1200 -2 1400 22 1600 10 C1700 4 1760 12 1800 14 L1800 260 L-200 260 Z" fill="#fbfdff"/><path d="M-200 30 C100 18 300 40 600 26 C900 14 1200 38 1500 24 C1650 18 1750 28 1800 30" stroke="#d7e6f8" stroke-width="10" fill="none"/></svg>` });
  const palcoAtores = el('div', { class: 'cn-atores' });
  mundo.append(neveChao);
  mundoAtores.append(palcoAtores);
  const etiquetas = el('div', { class: 'cn-etiquetas', 'aria-hidden': 'true' });
  const canvas = el('canvas', { class: 'cn-particulas', 'aria-hidden': 'true' });
  const flash = el('div', { class: 'cn-flash', 'aria-hidden': 'true' });
  const vinheta = el('div', { class: 'cn-vinheta', 'aria-hidden': 'true' });

  // Jev panel: the latency ribbon and its decisions.
  const chip = (cls, rot) => el('div', { class: 'cn-chip ' + cls, title: rot }, [el('span', { class: 'ic', 'aria-hidden': 'true' }), el('span', { class: 'tx' }), el('b', { class: 'pc mj-num' })]);
  const chips = { lugar: chip('k-lugar', 'Place'), hora: chip('k-hora', 'Time of day'), clima: chip('k-clima', 'Weather'), humor: chip('k-humor', 'Scene mood') };
  const fita = el('div', { class: 'cn-fita' }, [api.fita.no]);
  const hud = el('div', { class: 'cn-hud' }, [fita, el('div', { class: 'cn-chips', 'aria-live': 'polite' }, Object.values(chips))]);
  const evento = el('div', { class: 'cn-evento', 'aria-live': 'polite', 'aria-atomic': 'true' });
  const direcoesHud = el('div', { class: 'cn-chips-direcao', 'aria-live': 'polite' });
  hud.append(evento, direcoesHud);

  // Large narration caption.
  const legFin = el('span', { class: 'fin' }), legPar = el('span', { class: 'par' });
  const legenda = el('p', { class: 'cn-legenda vazia' }, [legFin, legPar]);

  // Teleprompter: current script line, progress counter, and controls.
  const teleFrase = el('p', { class: 'cn-tele-frase', 'aria-live': 'polite', 'aria-atomic': 'true', text: '' });
  const teleContador = el('span', { class: 'cn-tele-progresso', text: '' });
  const teleModo = el('span', { class: 'cn-tele-modo', text: '🎙 Read the line' });
  const teleParar = el('button', { class: 'cn-tele-btn ghost', type: 'button', onclick: () => pararRoteiro() }, ['Stop']);
  const teleprompter = el('div', { class: 'cn-teleprompter oculto' }, [
    el('div', { class: 'cn-tele-cab' }, [teleModo, teleContador]),
    teleFrase,
    el('div', { class: 'cn-tele-acoes' }, [teleParar]),
  ]);

  // Scripts act as a teleprompter: show each line for the person to read aloud.
  const modoDosCartoes = () => (modoMinecraft ? 'minecraft' : presetAtual === 'livre' ? 'livre' : presetAtual);
  const ROTULO_MODOS = {
    livre: 'or practice with a free-form story:',
    minecraft: 'or practice a Minecraft adventure:',
    hubiss: 'or practice a Hubiss presentation:',
    celit: 'or practice a CELIT presentation:',
    datasnap: 'or practice a DataSnap presentation:',
    qualhora: 'or practice a QualHora presentation:',
  };

  const prontasCont = el('div', { class: 'cn-prontas' });
  function desenharProntas() {
    const modo = modoDosCartoes();
    const lista = roteirosDoModo(modo);
    prontasCont.replaceChildren(el('span', { text: ROTULO_MODOS[modo] || ROTULO_MODOS.livre }));
    for (const rot of lista) {
      const cartao = el('div', { class: 'cn-cartao-modo', 'data-roteiro': rot.id }, [
        el('span', { class: 'cn-cartao-titulo', text: rot.titulo }),
        el('div', { class: 'cn-cartao-acoes' }, [
          el('button', {
            class: 'cn-cartao-acao',
            type: 'button',
            title: 'Show the text and watch the scene appear as you tell the story aloud',
            onclick: () => iniciarRoteiro(rot.id),
          }, ['🎙 Speak now']),
        ]),
      ]);
      prontasCont.append(cartao);
    }
  }
  desenharProntas();
  const papel = el('div', { class: 'cn-papel' }, [
    el('div', { class: 'cn-rabiscos', 'aria-hidden': 'true', html: `<svg viewBox="0 0 1600 900" preserveAspectRatio="xMidYMid slice"><g fill="none" stroke="#7cc8f0" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" opacity=".55"><path class="risco" d="M-20 700 C200 660 420 690 640 676 C880 660 1100 694 1340 676 C1460 668 1540 676 1620 690"/><circle class="risco" cx="230" cy="190" r="58"/><path class="risco" d="M230 106 v-26 M230 274 v26 M146 190 h-26 M314 190 h26 M170 130 l-18 -18 M290 130 l18 -18 M170 250 l-18 18 M290 250 l18 18"/><path class="risco" d="M1180 220 c-40 0 -54 -50 -14 -62 c6 -40 66 -46 82 -12 c30 -18 70 6 60 40 c34 10 30 56 -8 58 Z"/><path class="risco" d="M1330 610 l60 -130 l60 130 M1352 560 h76 M260 640 c0 -60 30 -90 60 -90 c30 0 60 30 60 90"/></g></svg>` }),
    el('div', { class: 'cn-papel-txt' }, [
      el('p', { class: 'cn-papel-sobre', text: 'Speak and the scene appears' }),
      el('h2', { text: 'Once upon a time…' }),
      el('p', { class: 'cn-papel-dica', text: 'Press the microphone and tell a story: the setting, characters, and their actions become a cartoon as you speak.' }),
      prontasCont,
    ]),
  ]);

  const tela = el('div', { class: 'cn-tela h-dia', role: 'img', 'aria-label': 'Blank scene: tell a story and watch it appear' }, [ceu, mundo, mundoLuz, mundoAtores, canvas, flash, vinheta, etiquetas, hud, papel]);

  const barra = api.voz.barraVoz({
    dica: 'Press the microphone and tell a story',
    placeholder: 'Or type part of the story and press Enter',
    onTexto: (fin, par) => {
      mostrarLegenda(fin, par);
      if (playerAtual) alimentarLeitura(fin);
    },
    // Speaking or typing during a script ends it and gives scene control to the person.
    // In read-along mode, speech does NOT end the script or replace the scene; it reads the displayed text.
    onPausa: (texto) => { if (!playerAtual) aoFalar(texto); },
  });
  const btNova = el('button', { class: 'cn-nova', type: 'button', onclick: () => { pararDemo(); pararRoteiro(); novaHistoria(); } }, ['↺ New story']);
  const btMinecraft = el('button', { class: 'cn-btn-minecraft' + (modoMinecraft ? ' ativo' : ''), type: 'button', onclick: () => alternarModoMinecraft() }, [
    el('span', { text: '⛏️' }),
    el('span', { class: 'cn-txt-mc', text: modoMinecraft ? 'Minecraft: ON' : 'Minecraft: OFF' }),
  ]);
  const FORMATOS_ESTUDIO = ['off', '16:9', '9:16'];
  const ROTULOS_ESTUDIO = { 'off': '🎬 Studio', '16:9': '🎬 16:9 (YouTube)', '9:16': '📱 9:16 (TikTok)' };
  const btEstudio = el('button', { class: 'cn-btn-estudio', type: 'button', onclick: () => alternarFormatoEstudio() }, [
    el('span', { class: 'cn-txt-estudio', text: ROTULOS_ESTUDIO['off'] }),
  ]);

  // Brand preset bar.
  const marcasPresets = [
    { id: 'hubiss', label: '🏢 Hubiss', lugar: 'galpao_hubiss' },
    { id: 'celit', label: '📱 CELIT', lugar: 'loja_celit' },
    { id: 'datasnap', label: '⚡ DataSnap', lugar: 'datacenter_datasnap' },
    { id: 'qualhora', label: '⏰ QualHora', lugar: 'clinica_qualhora' },
    { id: 'livre', label: '🎨 Free Play', lugar: 'praia' },
  ];
  const barPresets = el('div', { class: 'cn-presets-marcas' });
  marcasPresets.forEach((m) => {
    const bt = el('button', {
      class: 'cn-btn-preset' + (presetAtual === m.id ? ' ativo' : ''),
      type: 'button',
      onclick: () => selecionarPresetMarca(m)
    }, [m.label]);
    barPresets.append(bt);
  });

  const badgeMetrica = el('div', { class: 'cn-badge-metrica' });
  tela.append(badgeMetrica);

  raiz.append(defs, barPresets, el('div', { class: 'cn-palco' }, [tela, teleprompter, legenda]), el('div', { class: 'cn-controles' }, [barra.no, btEstudio, btMinecraft, btNova, som.botao(el)]));
  area.append(raiz);
  // Speaking or typing during or after the demo starts a new story and stops the demo immediately.
  barra.no.addEventListener('click', (e) => { if ((historiaDaDemo || ctlDemo) && e.target.closest('.mj-voz-mic')) { pararDemo(); novaHistoria(); } }, true);
  barra.no.addEventListener('keydown', (e) => { if ((historiaDaDemo || ctlDemo) && e.key === 'Enter' && e.target.closest('.mj-voz-campo')) { pararDemo(); novaHistoria({ manterCampo: true }); } }, true);

  const clima = criarClima(canvas, { aoRelampago: relampago, somLigado: () => som.ligado, reduzMovimento: reduz });

  // ---------- Scaled world: 1600 × 900, covering the screen and anchored to the ground ----------
  function medir() {
    const r = tela.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const s = Math.max(r.width / MUNDO_L, r.height / MUNDO_A);
    const tx = (r.width - MUNDO_L * s) / 2, ty = r.height - MUNDO_A * s;
    for (const m of MUNDOS) m.style.transform = `translate(${tx}px, ${ty}px) scale(${s})`;
    vis = { x0: MUNDO_L / 2 - r.width / s / 2, x1: MUNDO_L / 2 + r.width / s / 2, y0: MUNDO_A - r.height / s, s };
    tela.style.setProperty('--esc', s.toFixed(4));
    clima.medir();
    posicionar(true);
  }
  new ResizeObserver(() => medir()).observe(tela);

  // ---------- Camera: slow drift plus mouse movement; distant layers move less for parallax ----------
  let cam = 0, camAlvo = 0, mouse = 0;
  tela.addEventListener('pointermove', (e) => { const r = tela.getBoundingClientRect(); mouse = ((e.clientX - r.left) / r.width - 0.5) * -70; });
  tela.addEventListener('pointerleave', () => { mouse = 0; });
  function camera(t) {
    camAlvo = Math.sin(t / 9000) * 26 + mouse;
    cam += (camAlvo - cam) * 0.04;
    for (const m of MUNDOS) m.style.setProperty('--cam', cam.toFixed(2));
    requestAnimationFrame(camera);
  }
  if (!reduz) requestAnimationFrame(camera);

  // ---------- Lighting (animated color grading) ----------
  let luzAtual = matrizLuz({ hora: 'dia', clima: 'limpo', humor: 'calmo', modo: 'ceu' }), luzDe = luzAtual, luzAlvo = luzAtual, luzT0 = 0, luzRaf = 0;
  function luz() {
    const modo = !cena.lugar ? 'ceu' : cenarioAtual && cenarioAtual.interior ? 'interior' : cenarioAtual ? cenarioAtual.ceu : 'ceu';
    luzAlvo = matrizLuz({ hora: cena.hora, clima: cena.clima, humor: cena.humor, modo });
    luzDe = luzAtual.slice(); luzT0 = performance.now();
    if (reduz) { luzAtual = luzAlvo; pintarLuz(luzAtual); return; }
    if (!luzRaf) luzRaf = requestAnimationFrame(passoLuz);
  }
  function passoLuz(t) {
    const k = Math.min(1, (t - luzT0) / 1600), e = ease(k);
    luzAtual = luzDe.map((v, i) => v + (luzAlvo[i] - v) * e);
    pintarLuz(luzAtual);
    luzRaf = k < 1 ? requestAnimationFrame(passoLuz) : 0;
  }

  // ---------- Sky, time of day, and scene weather ----------
  function aplicarCeu() {
    const especial = cenarioAtual ? cenarioAtual.ceu : 'ceu';
    tela.className = ['cn-tela', 'h-' + cena.hora, 't-' + cena.clima, 'm-' + cena.humor, 'l-' + (cena.lugar || 'vazio'), 'ceu-' + especial, cenarioAtual && cenarioAtual.interior ? 'interior' : '', papelAberto ? 'com-papel' : '', modoMinecraft ? 'modo-minecraft' : ''].filter(Boolean).join(' ');
  // Indoors, rain and snow appear only through the window; particles stay behind the wall.
    const interior = !!(cenarioAtual && cenarioAtual.interior);
    if (interior && canvas.parentNode !== ceu) ceu.append(canvas);
    if (!interior && canvas.parentNode !== tela) tela.insertBefore(canvas, flash);
    clima.medir();
    const paleta = ['deserto', 'praia'].includes(cena.lugar) ? 'areia' : cena.lugar === 'montanha' ? 'neve' : 'folhas';
    clima.definir(papelAberto ? 'limpo' : cena.clima, { agua: especial === 'agua', espaco: especial === 'espaco', noite: cena.hora === 'noite', paleta });
    neveChao.classList.toggle('on', (cena.clima === 'neve' || cena.clima === 'nevasca' || cena.clima === 'granizo') && !interior && especial === 'ceu' && cena.lugar !== 'montanha');
    luz();
    descrever();
  }
  function relampago() {
    if (reduz) return;
    flash.classList.remove('on'); void flash.offsetWidth; flash.classList.add('on');
  }

  // ---------- Locations switch like a pop-up book: the old one folds down and the new one rises from back to front ----------
  let cenarioAtual = null, camadasAtuais = [];
  function trocarLugar(id, { silencioso = false, casa = casaAtual, estadoCasa: estado = estadoCasa, atualizar = false } = {}) {
    if (cenarioAtual && cenarioAtual.id === id && !atualizar) return;
    const novo = desenharCenario(id, u, { casa, estadoCasa: estado });
    const velhas = camadasAtuais;
    camadasAtuais = [];
    ['frente', 'perto', 'meio', 'longe', 'luzes'].forEach((nome, i) => {
      const v = velhas.find((c) => c.nome === nome); if (!v) return;
      if (reduz) { v.no.remove(); return; }
      const a = v.no.animate([{ transform: 'rotateX(0deg)', opacity: 1 }, { transform: 'rotateX(86deg)', opacity: 0 }], { duration: 420, delay: i * 55, easing: 'cubic-bezier(.5,0,.75,0)', fill: 'forwards' });
      a.onfinish = () => v.no.remove();
    });
    ['longe', 'meio', 'perto', 'frente', 'luzes'].forEach((nome, i) => {
      const html = novo.camadas[nome]; if (!html) return;
      const no = el('div', { class: 'cn-camada c-' + nome, html });
      no.style.setProperty('--prof', PROF[nome]);
      if (nome === 'luzes') mundoLuz.append(no);
      else if (nome === 'frente') mundoAtores.append(no);
      else mundo.insertBefore(no, neveChao);
      camadasAtuais.push({ nome, no });
      if (!reduz) no.animate([{ transform: 'rotateX(84deg)', opacity: 0 }, { transform: 'rotateX(-5deg)', opacity: 1, offset: 0.72 }, { transform: 'rotateX(0deg)', opacity: 1 }],
        { duration: 680, delay: (velhas.length ? 300 : 60) + Math.min(i, 3) * 110, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'backwards' });
      else no.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 300, fill: 'backwards' });
    });
    casaAtual = casa;
    estadoCasa = estado;
    cenarioAtual = novo;
    for (const m of MUNDOS) m.style.setProperty('--chao', novo.chao);
    if (!silencioso) som.whoosh();
  // Characters hop when the world changes.
    for (const a of atores.values()) if (!a.saindo) { a.el.classList.remove('pulinho'); void a.el.offsetWidth; a.el.classList.add('pulinho'); }
    aplicarCeu();
    posicionar();
  }

  // ---------- Characters and objects ----------
  const VEICULO_ACAO = { parado: 'parado', andando: 'andando', correndo: 'correndo', voando: 'voando' };
  function criarAtor(id, perfil = null) {
    const item = CAT[id];
    const aparencia = perfil || resolverAparencia(item);
    const d = desenho(item, u, aparencia, { voxel: modoMinecraft });
    const [x0, y0, w, h] = d.caixa;
    const alt = item.altura * (item.fundo ? 1 : ESCALA[item.tipo] || 1) * (aparencia?.escala || 1);
    const larg = alt * w / h;
    const no = el('div', { class: `cn-ator tipo-${item.tipo}${item.veiculo ? ' veiculo' : ''}${item.voa ? ' flutua' : ''} id-${id} ac-parado`, 'data-id': id });
    no.style.setProperty('--w', larg.toFixed(1)); no.style.setProperty('--h', alt);
    if (aparencia?.corCorpo) no.style.setProperty('--cn-corpo', aparencia.corCorpo);
    const cab = cabecaDe(item);
    no.style.setProperty('--hx', cab.x); no.style.setProperty('--hy', cab.y); no.style.setProperty('--oy', cab.olhos);
    if (cab.boca) { no.style.setProperty('--bx', cab.boca[0]); no.style.setProperty('--by', cab.boca[1]); }
    no.classList.add('olha-' + item.olha);
    no.innerHTML = `<div class="cn-sombra"></div><div class="cn-pop"><div class="cn-mov"><div class="cn-vira"><div class="cn-corpo">`
      + `<svg class="cn-sprite" viewBox="${x0} ${y0} ${w} ${h}" aria-hidden="true">${d.svg}</svg></div></div><div class="cn-fx"></div></div></div>`;
    if (id === 'balao') no.querySelector('.cn-mov').insertAdjacentHTML('afterbegin', '<i class="cn-cordao"></i>');
    const tag = el('div', { class: 'cn-tag' });
    etiquetas.append(tag);
    const ator = { id, item, aparencia, el: no, acao: 'parado', ordem: ++ordem, x: 800, y: CHAO_PERS, saindo: false, olha: item.olha, alt, larg, altBase: alt / (aparencia?.escala || 1), largBase: larg / (aparencia?.escala || 1), fx: no.querySelector('.cn-fx'), corpo: no.querySelector('.cn-corpo'), tag };
    return ator;
  }
  function equipar(a, tipo, slot = 'mao-d') {
    const aliases = {
      espada: ['mc_espada', 'espada_brinquedo', 'katana', 'sabre', 'florete'],
      lanca: ['lanca', 'mc_tridente', 'alabarda'],
      arco: ['mc_arco', 'arco_brinquedo', 'mc_besta'],
      escudo: ['mc_escudo', 'escudo_madeira'],
      machado: ['machado', 'mc_machado'],
      martelo: ['mc_maca_guerra', 'martelo'],
      adaga: ['adaga', 'punhal'],
      cajado: ['cajado_magico', 'bordao', 'varinha'],
      picareta: ['mc_picareta', 'picareta_ferro'],
      pa: ['mc_pa', 'pa'],
      enxada: ['enxada'],
      regador: ['regador'],
      colher: ['colher'],
      pincel: ['pincel'],
      vassoura: ['vassoura'],
    };
    const candidato = (aliases[tipo] || []).map((id) => CAT[id]).find(Boolean);
    const grupo = a.corpo.querySelector(`[data-socket="${slot}"]`);
    if (!grupo || !candidato || a.equipamentos?.[slot] === candidato.id) return;
    if (atores.has(candidato.id)) sair(candidato.id);
    grupo.replaceChildren();
    const imagem = document.createElementNS('http://www.w3.org/2000/svg', 'image');
    imagem.setAttribute('href', u(candidato.img));
    imagem.setAttribute('x', slot === 'costas' ? '-28' : '-38');
    imagem.setAttribute('y', slot === 'costas' ? '-30' : '-42');
    imagem.setAttribute('width', slot === 'costas' ? '56' : '84');
    imagem.setAttribute('height', slot === 'costas' ? '56' : '84');
    imagem.setAttribute('preserveAspectRatio', 'xMidYMid meet');
    grupo.append(imagem);
    a.equipamentos ||= {};
    a.equipamentos[slot] = candidato.id;
  }
  function guardarEquipamento(a) {
    for (const slot of ['mao-d', 'mao-e']) {
      const id = a.equipamentos?.[slot];
      if (!id) continue;
      const tipo = id.includes('escudo') ? 'escudo' : id.includes('machado') ? 'machado' : id.includes('arco') ? 'arco' : id.includes('lanca') || id.includes('tridente') ? 'lanca' : id.includes('martelo') || id.includes('maca') ? 'martelo' : id.includes('adaga') || id.includes('punhal') ? 'adaga' : 'espada';
      equipar(a, tipo, 'costas');
      a.corpo.querySelector(`[data-socket="${slot}"]`)?.replaceChildren();
      delete a.equipamentos[slot];
    }
  }

  function atualizarAparencia(a, texto = '') {
    const aparencia = texto && typeof texto === 'object' ? texto : resolverAparencia(a.item, texto, a.aparencia);
    if (!aparencia) return;
    a.aparencia = aparencia;
    const sprite = a.corpo.querySelector('.cn-sprite');
    sprite.querySelector('.cn-aparencia')?.remove();
    const camada = camadasAparencia(aparencia, a.item.id);
    if (camada) {
      const face = sprite.querySelector('.cn-face-overlay');
      if (face) face.insertAdjacentHTML('beforebegin', camada);
      else sprite.insertAdjacentHTML('beforeend', camada);
    }
    a.larg = a.largBase * (aparencia.escala || 1);
    a.el.style.setProperty('--w', a.larg.toFixed(1));
    a.el.style.setProperty('--h', a.alt);
    if (aparencia.corCorpo) a.el.style.setProperty('--cn-corpo', aparencia.corCorpo);
  }
  function entrar(id, acao, atraso = 0, aparencia = null) {
  // The stage draws ambient sun, moon, stars, and clouds based on the time of day and weather.
    if (CAT[id] && CAT[id].ambiente) return;
    if ([...atores.values()].some((ator) => Object.values(ator.equipamentos || {}).includes(id))) return;
    if (atores.has(id)) { const a = atores.get(id); if (a.saindo) { a.saindo = false; a.el.classList.remove('sai'); } if (aparencia) atualizarAparencia(a, aparencia); if (acao) definirAcao(a, acao); return; }
    const a = criarAtor(id, aparencia);
    if (a.item.casa) a.el.classList.add('cn-casa-catalogo');
    atores.set(id, a);
    definirAcao(a, acao || 'parado', true);
    posicionar();
    a.el.style.setProperty('--atraso', atraso + 'ms');
    a.el.classList.add('entra');
    palcoAtores.append(a.el);
    garantirMundo();
    mostrarTag(a, nomeExibicao(a.item), atraso + 380);
    setTimeout(() => { if (!a.saindo) { if (modoMinecraft) tocarSomPop({ mudo: !som.ligado }); else som.pop(); } }, atraso + 60);
  }

  function sair(id) {
    const a = atores.get(id); if (!a || a.saindo) return;
    a.saindo = true;
    const lado = a.x < (vis.x0 + vis.x1) / 2 ? -1 : 1;
    const voa = a.acao === 'voando' || a.item.voa;
    a.el.style.setProperty('--fuga', (lado * (vis.x1 - vis.x0) * (voa ? 0.25 : 0.7)).toFixed(0));
    a.el.style.setProperty('--fuga-y', voa ? '-760' : '0');
    a.el.classList.add('sai');
    a.tag.classList.remove('on');
    setTimeout(() => { if (a.saindo) { a.el.remove(); a.tag.remove(); atores.delete(id); posicionar(); descrever(); } }, reduz ? 50 : 1100);
    posicionar();
  }

  function definirAcao(a, acao, primeira = false) {
    if (a.item.veiculo) acao = VEICULO_ACAO[acao] && a.item.veiculo.includes(acao) ? acao : 'parado';
    if (!primeira && a.acao === acao) return;
    const detalhe = ACAO_POR_ID[acao];
    if (detalhe?.tipoArma) {
      const slotArma = detalhe.tipoArma === 'escudo' ? 'mao-e' : 'mao-d';
      equipar(a, detalhe.tipoArma, slotArma);
      if (acao === 'ac_corte_duplo') equipar(a, detalhe.tipoArma, 'mao-e');
      else if (slotArma === 'mao-d') a.corpo.querySelector('[data-socket="mao-e"]')?.replaceChildren();
      a.corpo.querySelector('[data-socket="costas"]')?.replaceChildren();
      if (a.equipamentos) delete a.equipamentos.costas;
    } else if (['parado', 'andando', 'correndo', 'pulando'].includes(acao) && (a.equipamentos?.['mao-d'] || a.equipamentos?.['mao-e'])) guardarEquipamento(a);
    const antes = a.acao;
    a.el.classList.remove(classeAcao[a.acao] || 'ac-' + a.acao);
    if (familiaAcao[a.acao]) a.el.classList.remove(familiaAcao[a.acao]);
    a.acao = acao;
    a.el.classList.add(classeAcao[acao] || 'ac-' + acao);
    if (familiaAcao[acao]) a.el.classList.add(familiaAcao[acao]);
    a.el.dataset.acao = acao;
    if (detalhe?.pose != null) {
      const pose = Number(detalhe.pose) || 0;
      const angulo = 20 + (pose % 20) * 2;
      a.el.style.setProperty('--pose-shift', `${-(4 + (pose % 7) * 1.4)}px`);
      a.el.style.setProperty('--pose-angle', `${angulo}deg`);
      a.el.style.setProperty('--pose-angle-neg', `${-angulo}deg`);
      a.el.style.setProperty('--pose-duration', `${(0.42 + (pose % 8) * 0.045).toFixed(2)}s`);
      a.el.style.setProperty('--pose-scale', `${(1.01 + (pose % 10) * 0.002).toFixed(3)}`);
    }
    a.fx.innerHTML = efeitos(a);
  // Smooth takeoff and landing: raise the character from the ground to flight height.
    if (!primeira && !reduz && !a.item.veiculo && (acao === 'voando') !== (antes === 'voando')) {
      const cls = acao === 'voando' ? 'decola' : 'pousa';
      a.el.classList.remove('decola', 'pousa'); void a.el.offsetWidth; a.el.classList.add(cls);
      setTimeout(() => a.el.classList.remove(cls), 900);
    }
    if (!primeira) mostrarTag(a, (a.item.veiculo ? { parado: 'parado', andando: 'andando', correndo: 'a toda!', voando: 'voando!' }[acao] : FALAS_ACAO[acao] || nomeAcao[acao]) || acao);
    orientar(a);
    if (!primeira && (acao === 'comendo' || antes === 'comendo' || acao === 'correndo' || antes === 'correndo')) posicionar();
  }
  const SVG_NS = 'http://www.w3.org/2000/svg';
  const criarSvgNo = (nome, atributos) => {
    const no = document.createElementNS(SVG_NS, nome);
    for (const [chave, valor] of Object.entries(atributos)) no.setAttribute(chave, String(valor));
    return no;
  };
  function aplicarExpressao(a, id) {
    const expressao = EXPRESSAO_POR_ID[id];
    const overlay = a.corpo.querySelector('[data-face-overlay]');
    if (!expressao || !overlay || a.expressao === id) return;
    const regiao = (nome) => overlay.querySelector(`[data-face-region="${nome}"]`);
    const sobrancelhas = regiao('sobrancelhas');
    const olhos = regiao('olhos');
    const boca = regiao('boca');
    const bochechas = regiao('bochechas');
    const dSobrancelha = {
      arqueada: ['M96 118 Q108 108 119 118', 'M137 118 Q148 108 160 118'],
      neutra: ['M96 118 Q108 116 119 118', 'M137 118 Q148 116 160 118'],
      erguida: ['M96 116 Q108 104 119 114', 'M137 114 Q148 104 160 116'],
      triste: ['M96 112 Q108 118 119 124', 'M137 124 Q148 118 160 112'],
      franzida: ['M96 122 Q108 115 119 108', 'M137 108 Q148 115 160 122'],
      assimetrica: ['M96 112 Q108 106 119 116', 'M137 118 Q148 116 160 122'],
    }[expressao.sobrancelhas];
    sobrancelhas.replaceChildren(...dSobrancelha.map((d) => criarSvgNo('path', { d, fill: 'none', stroke: '#49312b', 'stroke-width': 5, 'stroke-linecap': 'round' })));
    sobrancelhas.setAttribute('opacity', '1');
    const ol = expressao.olhos;
    if (ol === 'coracoes') {
      const heart = (x) => criarSvgNo('path', { d: `M${x} 139 C${x - 17} 129 ${x - 13} 115 ${x} 125 C${x + 13} 115 ${x + 17} 129 ${x} 139 Z`, fill: '#e64b68' });
      olhos.replaceChildren(heart(108), heart(148));
    } else if (ol === 'fechados' || ol === 'piscando') {
      const leftClosed = criarSvgNo('path', { d: 'M98 136 Q108 145 118 136', fill: 'none', stroke: '#30251f', 'stroke-width': 4, 'stroke-linecap': 'round' });
      const right = ol === 'fechados'
        ? criarSvgNo('path', { d: 'M138 136 Q148 145 158 136', fill: 'none', stroke: '#30251f', 'stroke-width': 4, 'stroke-linecap': 'round' })
        : criarSvgNo('ellipse', { cx: 148, cy: 135, rx: 7, ry: 9, fill: '#fff', stroke: '#30251f', 'stroke-width': 2 });
      olhos.replaceChildren(leftClosed, right);
    } else if (ol === 'espiral') {
      olhos.replaceChildren(...[108, 148].map((x) => criarSvgNo('path', { d: `M${x} 135 c-8 -11 -18 2 -6 9 c10 6 18 -8 9 -15`, fill: 'none', stroke: '#6444a6', 'stroke-width': 3 })));
    } else {
      const rx = ol === 'arregalados' ? 8 : 7, ry = ol === 'semicerrados' ? 5 : ol === 'arregalados' ? 11 : 9;
      const dx = ol === 'distantes' ? -3 : ol === 'desviados' ? 3 : 0;
      const eyes = [108, 148].flatMap((x) => [
        criarSvgNo('ellipse', { cx: x, cy: 135, rx, ry, fill: '#fff', stroke: '#30251f', 'stroke-width': 1.6 }),
        criarSvgNo('circle', { cx: x + dx, cy: 136, r: 3.5, fill: '#30251f' }),
      ]);
      olhos.replaceChildren(...eyes);
    }
    olhos.setAttribute('opacity', '1');
    const bocas = {
      sorriso_aberto: 'M110 161 Q128 180 146 161',
      sorriso: 'M112 163 Q128 176 144 163',
      gargalhada: 'M108 159 Q128 190 148 159 Q144 185 128 185 Q112 182 108 159 Z',
      risadinha: 'M116 163 Q128 174 140 163',
      sorriso_largo: 'M107 160 Q128 184 149 160',
      sorriso_torto: 'M111 164 Q132 178 146 159',
      boquiaberta_sorriso: 'M111 159 Q128 178 145 159 Q145 177 128 180 Q111 177 111 159 Z',
      sorriso_suave: 'M114 164 Q128 173 142 164',
      lingua: 'M110 161 Q128 180 146 161 Q144 180 128 182 Q112 178 110 161 Z',
      sorriso_malicioso: 'M112 164 Q130 174 145 159',
      choro_aberto: 'M112 170 Q128 150 144 170 Q144 183 128 184 Q112 183 112 170 Z',
      tremula: 'M112 166 l6 -4 l6 5 l6 -5 l6 4 l8 -3',
      linha: 'M115 166 H141',
      canto_caido: 'M113 168 Q128 158 143 168',
      suspiro: 'M115 167 Q128 164 141 167',
      biquinho: 'M119 164 Q128 157 137 164 Q128 175 119 164 Z',
      grito: 'M117 160 Q128 153 139 160 Q143 182 128 184 Q113 182 117 160 Z',
      sorriso_tenso: 'M112 164 Q128 172 144 164',
      linha_tensa: 'M114 165 l5 -2 l5 2 l5 -2 l5 2 l5 -2',
      dentes: 'M111 160 Q128 177 145 160 V171 Q128 180 111 171 Z',
      protesto: 'M113 169 Q128 158 143 169',
      careta_nojo: 'M114 165 Q124 171 141 160',
      sorriso_cetico: 'M113 164 Q128 170 144 161',
      boquiaberta: 'M117 158 Q128 153 139 158 Q142 180 128 182 Q114 180 117 158 Z',
      o_redondo: 'M119 157 Q128 151 137 157 Q141 181 128 183 Q115 181 119 157 Z',
      o_pequeno: 'M121 161 Q128 157 135 161 Q138 174 128 176 Q118 174 121 161 Z',
      bocejo: 'M115 158 Q128 151 141 158 Q145 187 128 188 Q111 187 115 158 Z',
      careta_dor: 'M112 170 Q128 155 144 170',
    };
    const mouth = bocas[expressao.boca] || bocas.sorriso;
    const aberta = ['gargalhada', 'boquiaberta_sorriso', 'choro_aberto', 'grito', 'dentes', 'boquiaberta', 'o_redondo', 'o_pequeno', 'bocejo', 'lingua'].includes(expressao.boca);
    const forma = criarSvgNo('path', { d: mouth, fill: aberta ? '#8f3f47' : 'none', stroke: '#8f3f47', 'stroke-width': aberta ? 2 : 4, 'stroke-linecap': 'round' });
    boca.replaceChildren(forma);
    if (expressao.boca === 'dentes') boca.append(criarSvgNo('path', { d: 'M114 166 H142', stroke: '#fff', 'stroke-width': 3 }));
    if (expressao.boca === 'lingua') boca.append(criarSvgNo('path', { d: 'M120 177 Q128 168 136 177 Q133 184 128 184 Q123 184 120 177', fill: '#f28a9a' }));
    boca.setAttribute('opacity', '1');
    bochechas.setAttribute('opacity', String(expressao.bochechas));
    a.expressao = id;
    a.el.dataset.expressao = id;
  }

  function efeitos(a) {
    const f = (arq, cls, extra = '') => `<img class="fx ${cls}" src="${u(arq)}" alt=""${extra}>`;
    const fala = { dormindo: f('fx-zzz.png', 'fx-zzz') + f('fx-zzz.png', 'fx-zzz b') + f('fx-zzz.png', 'fx-zzz c'), dancando: f('fx-notas.png', 'fx-notas') + f('fx-notas.png', 'fx-notas b'),
      chorando: f('fx-gota.png', 'fx-lagrima') + f('fx-gota.png', 'fx-lagrima b'), com_medo: f('fx-suor.png', 'fx-suor'), bravo: f('fx-raiva.png', 'fx-raiva'),
      comendo: f('fx-fatia.png', 'fx-fatia') + '<i class="fx-farelo"></i><i class="fx-farelo b"></i>', correndo: f('fx-poeira.png', 'fx-poeira'),
      rindo: f('fx-risada.png', 'fx-risada') + f('fx-risada.png', 'fx-risada b'), voando: f('fx-brilho.png', 'fx-brilho') + f('fx-brilho.png', 'fx-brilho b'),
      pulando: f('fx-poeira.png', 'fx-pouso'), nadando: '<i class="fx-bolha"></i><i class="fx-bolha b"></i><i class="fx-bolha c"></i>' }[a.acao] || '';
    const fogo = a.acao === 'bravo' && (a.id === 'dragao' || a.id === 'dinossauro') ? f('fx-fogo.png', 'fx-fogo') : '';
    return fala + fogo;
  }

  // Name and action tags stay outside the world layer so they remain bright at night and follow each character.
  let tagsRaf = 0;
  function mostrarTag(a, texto, atraso = 0) {
    clearTimeout(a.tTag);
    a.tTag = setTimeout(() => {
      if (a.saindo) return;
      a.tag.textContent = texto;
      a.tag.classList.remove('on'); void a.tag.offsetWidth; a.tag.classList.add('on');
      a.tagAte = performance.now() + 2300;
      if (!tagsRaf) tagsRaf = requestAnimationFrame(seguirTags);
      a.tTag = setTimeout(() => a.tag.classList.remove('on'), 2300);
    }, atraso);
  }
  function seguirTags(t) {
    const rt = tela.getBoundingClientRect();
    let algum = false;
    for (const a of atores.values()) {
      if (!a.tagAte || t > a.tagAte + 400) continue;
      algum = true;
      const r = a.corpo.getBoundingClientRect();
      const meia = a.tag.offsetWidth / 2 + 6;
      a.tag.style.left = Math.max(meia, Math.min(rt.width - meia, r.left + r.width / 2 - rt.left)).toFixed(1) + 'px';
      a.tag.style.top = (r.top - rt.top - 10).toFixed(1) + 'px';
    }
    tagsRaf = algum ? requestAnimationFrame(seguirTags) : 0;
  }

  // Facing direction: runners look right; stationary characters look toward the center of the scene.
  function orientar(a) {
    if (a.olha === 'frente') { a.el.classList.remove('virado'); return; }
    const praDireita = a.acao === 'correndo' || (a.acao !== 'andando' && a.x < (vis.x0 + vis.x1) / 2);
    a.el.classList.toggle('virado', a.olha === 'esq' ? praDireita : !praDireita);
  }

  // Positions: characters and small objects line up on the ground in arrival order without overlapping;
  // large objects (castles, houses, trees, rockets…) stay behind them. Place cake near whoever eats it and balloons near
  // whoever can hold them.
  const FUNDO_X = [0.84, 0.15, 0.5, 0.95, 0.05, 0.66, 0.33];
  const SEGURA = ['menina', 'menino', 'vovo', 'pirata', 'astronauta', 'super_heroi', 'bruxa', 'mago', 'robo', 'alienigena', 'macaco'];
  function posicionar(semAnimar = false) {
    const lista = [...atores.values()].filter((a) => !a.saindo).sort((a, b) => a.ordem - b.ordem);
    const larg = vis.x1 - vis.x0;
    const comedor = lista.find((a) => a.item.tipo === 'personagem' && a.acao === 'comendo');
    const humano = lista.find((a) => SEGURA.includes(a.id));
    const presoBolo = (a) => a.id === 'bolo' && comedor;
    const presoBalao = (a) => a.id === 'balao' && humano;
    const fila = lista.filter((a) => !a.item.fundo && !presoBolo(a) && !presoBalao(a));
    const gap = 46, m = Math.min(110, larg * 0.07);
    const total = fila.reduce((t, a) => t + a.larg, 0) + gap * Math.max(0, fila.length - 1);
    const k = Math.max(0.6, Math.min(1, (larg - 2 * m) / Math.max(1, total)));
    const sobra = Math.max(0, (larg - 2 * m) - total * k);
    const folga = fila.length > 1 ? Math.min(140, sobra / fila.length) : Math.min(140, sobra / 2);
    const passoExtra = fila.length > 1 ? Math.min(folga, 90) : 0;
    const largura = total * k + passoExtra * (fila.length - 1);
    let x = (vis.x0 + vis.x1) / 2 - largura / 2;
    fila.forEach((a, i) => {
      const w = a.larg * k;
      a.k = k; a.x = x + w / 2; x += w + gap * k + passoExtra;
      a.y = a.item.tipo === 'personagem' ? CHAO_PERS + (fila.length > 2 ? (i % 2 ? 12 : -6) : 0) : CHAO_FRENTE;
      a.anda = Math.max(14, Math.min(82, (gap * k + passoExtra) / 2 + 6));
    });
    let iF = 0;
    for (const a of lista) {
      if (fila.includes(a)) continue;
      a.k = 1; a.anda = 40;
      if (presoBolo(a)) { a.k = comedor.k || 1; a.x = comedor.x + comedor.larg * a.k * 0.42; a.y = comedor.y + 34; continue; }
  // Balloons float beside the holder's head, with the string reaching down to their hand.
      if (presoBalao(a)) {
        const kh = humano.k || 1;
        a.x = humano.x - humano.larg * kh * 0.5 - a.larg * 0.36;
        a.y = humano.y - humano.alt * kh + 112;
        const maoX = humano.x - humano.larg * kh * 0.3, maoY = humano.y - humano.alt * kh * 0.2;
        const pontaX = a.x - a.larg * 0.37, pontaY = a.y - 130;
        a.corda = [Math.hypot(maoX - pontaX, maoY - pontaY), -Math.atan2(maoX - pontaX, maoY - pontaY)];
        continue;
      }
      if (a.id === 'balao') a.corda = [118, 0.05];
      const f = FUNDO_X[iF++ % FUNDO_X.length];
      a.x = vis.x0 + larg * f; a.y = CHAO_FUNDO;
      if (a.id === 'barco' && cenarioAtual && cenarioAtual.agua) { a.y = 640; a.k = 0.78; }
    }
    for (const a of lista) {
      const s = a.el.style;
      s.setProperty('--x', a.x.toFixed(1)); s.setProperty('--y', a.y.toFixed(1)); s.setProperty('--k', (a.k || 1).toFixed(3));
      s.setProperty('--anda', (a.anda || 40).toFixed(0));
      if (a.corda) { s.setProperty('--corda', a.corda[0].toFixed(0)); s.setProperty('--corda-ang', a.corda[1].toFixed(3) + 'rad'); }
      s.zIndex = String(Math.round(a.y * 2) + (a.acao === 'correndo' ? 400 : 0));
      a.el.classList.toggle('preso', presoBalao(a) && true);
      if (a.acao === 'correndo') {
        s.setProperty('--saida', (vis.x1 + 160 - a.x).toFixed(0));
        s.setProperty('--entrada', (vis.x0 - 160 - a.x).toFixed(0));
        s.setProperty('--dur-corre', ((larg + 320) / 620).toFixed(2) + 's');
      }
      orientar(a);
    }
    if (semAnimar) for (const a of lista) { a.el.classList.add('sem-anim'); requestAnimationFrame(() => requestAnimationFrame(() => a.el.classList.remove('sem-anim'))); }
  }

  // If someone enters before a location is chosen, show the field around them.
  function garantirMundo() {
    if (papelAberto) fecharPapel();
    // A scene needs a setting: use the field until a location is chosen, and update the location chip.
    if (!cena.lugar && !cenarioAtual) {
      cena.lugar = 'campo';
      trocarLugar('campo', { silencioso: true });
      desenharChips();
    }
  }

  // ---------- Blank page ----------
  function fecharPapel() {
    if (!papelAberto) return;
    papelAberto = false;
    papel.classList.add('fecha');
    aplicarCeu();
  }
  function abrirPapel() {
    papelAberto = true;
    papel.classList.remove('fecha', 'falando');
    aplicarCeu();
  }

  // ---------- Caption ----------
  const NOMES = spec.catalogo.flatMap((c) => [c.nome, ...c.apelidos].map((n) => ({ id: c.id, n: semAcento(n) }))).filter((x) => x.n.length >= 2).sort((a, b) => b.n.length - a.n.length);
  function marcar(texto) {
    const chars = [...texto];
    const norm = chars.map((c) => { const n = semAcento(c); return n.length === 1 ? n : c.toLowerCase().slice(0, 1) || ' '; }).join('');
    const marcas = [];
    for (const { id, n } of NOMES) {
      if (!atores.has(id)) continue;
      let i = norm.indexOf(n);
      while (i >= 0) {
        const antes = i === 0 ? ' ' : norm[i - 1], depois = norm[i + n.length] || ' ';
        if (!/[a-z0-9]/.test(antes) && !/[a-z0-9]/.test(depois) && !marcas.some(([a, b]) => i < b && i + n.length > a)) marcas.push([i, i + n.length]);
        i = norm.indexOf(n, i + 1);
      }
    }
    marcas.sort((a, b) => a[0] - b[0]);
    const frag = document.createDocumentFragment();
    let p = 0;
    for (const [a, b] of marcas) { frag.append(chars.slice(p, a).join('')); frag.append(el('mark', { text: chars.slice(a, b).join('') })); p = b; }
    frag.append(chars.slice(p).join(''));
    return frag;
  }
  function mostrarLegenda(fin, par) {
    if (papelAberto && (fin || par)) papel.classList.add('falando');
    let t = fin || '';
    const max = window.innerWidth < 760 ? 70 : 128;
    const total = t.length + (par ? par.length + 1 : 0);
    if (total > max) {
      const corte = Math.max(0, total - max);
      t = t.slice(corte);
      const sp = t.indexOf(' '); if (sp > 0 && sp < 20) t = t.slice(sp + 1);
      t = '…' + t;
    }
    legFin.replaceChildren(marcar(t));
    legFin.append(par ? ' ' : '');
    legPar.textContent = par || '';
    legenda.classList.toggle('vazia', !(fin || par));
  }

  // ---------- Jev panel ----------
  function marcarChip(k, ic, tx, p, mudou) {
    const c = chips[k];
    c.querySelector('.ic').textContent = ic;
    c.querySelector('.tx').textContent = tx;
    c.querySelector('.pc').textContent = p != null ? Math.round(p * 100) + '%' : '';
    if (mudou) { c.classList.remove('mudou'); void c.offsetWidth; c.classList.add('mudou'); }
  }
  function desenharChips(r = {}, mudou = {}) {
    const p = (k) => { const a = r[k]; return a && a.probabilities ? Math.max(...Object.values(a.probabilities)) : null; };
    const lugar = cena.lugar ? LUG[cena.lugar] : null;
    marcarChip('lugar', lugar ? lugar.icone : '📖', lugar ? lugar.nome : 'Sem lugar ainda', mudou.lugar ? p('cenario') : null, mudou.lugar);
    marcarChip('hora', HOR[cena.hora].icone, HOR[cena.hora].nome, mudou.hora ? p('hora') : null, mudou.hora);
    marcarChip('clima', CLI[cena.clima].icone, CLI[cena.clima].nome, mudou.clima ? p('clima') : null, mudou.clima);
    marcarChip('humor', HUM[cena.humor].icone, HUM[cena.humor].nome, mudou.humor ? p('humor') : null, mudou.humor);
  }
  function descrever() {
    const quem = [...atores.values()].filter((a) => !a.saindo).map((a) => `${nomeExibicao(a.item)}${a.item.tipo === 'personagem' ? ' ' + FALAS_ACAO[a.acao] : ''}`);
    tela.setAttribute('aria-label', papelAberto ? 'Blank scene: tell a story and watch it appear'
      : `Scene: ${cena.lugar ? (LUG[cena.lugar]?.nome || cena.lugar) : 'field'}, ${HOR[cena.hora].nome.toLowerCase()}, ${CLI[cena.clima].nome.toLowerCase()}, ${HUM[cena.humor].nome.toLowerCase()} mood. ${quem.length ? 'On stage: ' + quem.join(', ') + '.' : 'No one on stage.'}`);
  }

  // ---------- Conversation with Jev ----------
  function trechoNovo(texto) {
    let novo = texto.startsWith(textoAplicado) ? texto.slice(textoAplicado.length).trim() : '';
    if (palavras(novo) < 6) novo = texto.split(/\s+/).slice(-Math.max(10, palavras(novo))).join(' ');
    return novo;
  }
  function elenco() {
    return [...atores.values()].filter((a) => !a.saindo).sort((a, b) => a.ordem - b.ordem).map((a) => ({ id: a.id, acao: a.acao, expressao: a.expressao || null }));
  }

  async function aoFalar(texto) {
    if (palavras(texto) < 3) return;
    const dados = { historia: texto.slice(-900), novo: trechoNovo(texto).slice(-300), modoMinecraft, cena: { lugar: cena.lugar, hora: cena.hora, clima: cena.clima }, elenco: elenco() };
    emVoo++;
    let r;
    try { r = await perguntar('cena', dados, `"${texto.slice(-38)}"`); } catch { r = null; } finally { emVoo--; }
    if (!r) return;
    aplicar(r, texto);
  }

  const top = (a) => { if (!a || !a.probabilities) return [null, 0]; return Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0]; };
  function aplicar(r, texto) {
    const trechoRecente = texto.startsWith(textoAplicado) ? texto.slice(textoAplicado.length).trim() : texto;
    textoAplicado = texto;
    detectarMetricasDeNegocio(texto);
    for (const ator of atores.values()) {
      const textoAtor = contextoAparencia(ator.item, trechoRecente);
      if (!ator.saindo && textoAtor) atualizarAparencia(ator, textoAtor);
    }
    const mudou = {};
    const [lug, pl] = top(r.cenario);
    const novoLugar = lug && lug !== 'manter' && lug !== cena.lugar && pl >= L.lugar ? lug : null;
    const [hor, ph] = top(r.hora);
    if (hor && hor !== 'manter' && hor !== cena.hora && ph >= L.hora) { cena.hora = hor; mudou.hora = true; }
    const [cli, pc] = top(r.clima);
    if (cli && cli !== 'manter' && cli !== cena.clima && pc >= L.clima) { cena.clima = cli; mudou.clima = true; if (['neve', 'nevasca', 'arco_iris', 'aurora', 'chuva_estrelas'].includes(cli)) som.ding(); }
    const [hum, pu] = top(r.humor);
    if (hum && hum !== cena.humor && pu >= L.humor) { cena.humor = hum; mudou.humor = true; }
    if (novoLugar) {
      cena.lugar = novoLugar;
      mudou.lugar = true;
      fecharPapel();
      trocarLugar(novoLugar);
      if (modoMinecraft) tocarSomBloco({ mudo: !som.ligado });
    }

    // Track who enters, leaves, and acts. Do not add a castle already used as the setting, or a house when the scene is indoors.
    const redundante = (id) => (id === 'castelo' && cena.lugar === 'castelo')
      || (id === 'casa' && (String(cena.lugar || '').startsWith('casa') || cena.lugar === 'escola'));
    const entram = [];
    for (const it of spec.catalogo) {
      const p = r['p_' + it.id] && r['p_' + it.id].noul;
      if (p == null) continue;
      const esta = atores.has(it.id) && !atores.get(it.id).saindo;
      if (!esta && p >= L.entra && !redundante(it.id)) entram.push([it, p]);
      else if (esta && (p <= L.sai || redundante(it.id))) sair(it.id);
    }
    const acaoDe = (id) => {
      const a = r['acao_' + id] || r['mov_' + id];
      const [ac, pa] = top(a);
      return ac && pa >= L.acao ? ac : null;
    };
    for (const a of atores.values()) {
      if (a.saindo) continue;
      const ac = acaoDe(a.id);
      if (ac) definirAcao(a, ac);
      const [expressao, probabilidade] = top(r['expressao_' + a.id]);
      if (expressao && expressao !== 'manter' && probabilidade >= L.acao) aplicarExpressao(a, expressao);
    }
    // Add a specifically named compound ("sand castle") even if Jev did not confirm it; it is too specific to omit.
    for (const id of citadosFortes(trechoRecente, { permiteMc: modoMinecraft })) {
      const it = CAT[id];
      if (!it || it.ambiente || redundante(id)) continue;
      if (atores.has(id) && !atores.get(id).saindo) continue;
      if (!entram.some(([x]) => x.id === id)) entram.push([it, 1]);
    }
    const lotados = [...atores.values()].filter((a) => !a.saindo && a.item.tipo === 'personagem').length;
    entram.sort((a, b) => b[1] - a[1]).forEach(([it], i) => {
      if (it.tipo === 'personagem' && lotados + i >= 9) return;
      const perfil = resolverAparencia(it, contextoAparencia(it, trechoRecente));
      entrar(it.id, acaoDe(it.id), (novoLugar ? 520 : 0) + i * 150, perfil);
      const [expressao, probabilidade] = top(r['expressao_' + it.id]);
      const ator = atores.get(it.id);
      if (ator && expressao && expressao !== 'manter' && probabilidade >= L.acao) aplicarExpressao(ator, expressao);
    });
    aplicarCombate(trechoRecente);
    aplicarDirecoes(trechoRecente);
    atualizarCasaNarrada(trechoRecente);
    desenharChips(r, mudou);
    descrever();
  }
  let eventoTimer = 0;
  function anunciarEvento(mensagem) {
    clearTimeout(eventoTimer);
    evento.textContent = mensagem;
    evento.classList.remove('on'); void evento.offsetWidth; evento.classList.add('on');
    eventoTimer = setTimeout(() => evento.classList.remove('on'), 3600);
  }
  function mencionado(item, texto) {
    const normal = ' ' + semAcento(texto).replace(/[^a-z0-9]+/g, ' ').replace(/\s+/g, ' ').trim() + ' ';
    return [item.nome, ...(item.apelidos || [])].some((nome) => {
      const termo = semAcento(nome).replace(/[^a-z0-9]+/g, ' ').replace(/\s+/g, ' ').trim();
      return termo.length > 1 && normal.includes(' ' + termo + ' ');
    });
  }
  function contextoAparencia(item, texto) {
    const norm = semAcento(texto);
    const termos = (alvo) => [alvo.nome, ...(alvo.apelidos || [])]
      .map((nome) => semAcento(nome).replace(/[^a-z0-9]+/g, ' ').trim()).filter((nome) => nome.length > 1);
    const posicao = (alvo) => {
      const matches = termos(alvo).map((nome) => ({ pos: norm.indexOf(nome), len: nome.length })).filter((x) => x.pos >= 0);
      return matches.sort((a, b) => a.pos - b.pos)[0];
    };
    const atual = posicao(item);
    if (!atual) return '';
    const proximos = spec.catalogo.map((alvo) => ({ ...posicao(alvo), id: alvo.id }))
      .filter((match) => match.pos > atual.pos).sort((a, b) => a.pos - b.pos);
    const fim = proximos[0]?.pos ?? norm.length;
    return texto.slice(atual.pos, fim);
  }
  function aplicarCombate(texto) {
    const t = semAcento(texto);
    if (!/\b(atacou|ataca|golpeou|golpeia|atingiu|acertou|feriu|esfaqueou|cortou|chutou|empurrou|disparou|lancou|arremessou|martelou)\b/.test(t)) return;
    const atacantes = [...atores.values()].filter((a) => {
      const acao = ACAO_POR_ID[a.acao];
      return !a.saindo && a.item.tipo === 'personagem' && acao?.familia === 'combate'
        && /golpe|dispar|estocada|arremess|lancar|corte|girar|rasteira|soco|chute|empurrao|martel|ataque/.test(a.acao);
    });
    if (!atacantes.length) return;
    const atacante = atacantes.find((a) => mencionado(a.item, texto)) || atacantes[0];
    const alvos = [...atores.values()].filter((a) => !a.saindo && a !== atacante && a.item.tipo === 'personagem');
    if (!alvos.length) return;
    const alvo = alvos.find((a) => mencionado(a.item, texto)) || alvos.reduce((p, a) => Math.abs(a.x - atacante.x) < Math.abs(p.x - atacante.x) ? a : p);
    alvo.el.style.setProperty('--recuo', alvo.x > atacante.x ? '45px' : '-45px');
    atacante.el.classList.remove('cn-atacando'); alvo.el.classList.remove('cn-atingido');
    void alvo.el.offsetWidth;
    atacante.el.classList.add('cn-atacando'); alvo.el.classList.add('cn-atingido');
    const faíscas = el('span', { class: 'cn-faíscas', 'aria-hidden': 'true' }, Array.from({ length: 6 }, (_, i) => el('i', { style: `--i:${i}` })));
    alvo.fx.replaceChildren(faíscas);
    const expressaoAnterior = alvo.expressao;
    aplicarExpressao(alvo, 'calma_dor');
    setTimeout(() => {
      atacante.el.classList.remove('cn-atacando'); alvo.el.classList.remove('cn-atingido');
      faíscas.remove();
      if (expressaoAnterior) aplicarExpressao(alvo, expressaoAnterior);
      else {
        alvo.corpo.querySelectorAll('[data-face-region]').forEach((no) => no.setAttribute('opacity', '0'));
        delete alvo.expressao; delete alvo.el.dataset.expressao;
      }
    }, 750);
    mostrarTag(alvo, '💥 ' + nomeExibicao(alvo.item) + ' was hit');
    anunciarEvento(`⚔️ ${nomeExibicao(atacante.item)} hit ${nomeExibicao(alvo.item)}`);
    if (modoMinecraft) tocarSomDano({ mudo: !som.ligado });
    else som.pop();
  }
  function emitirChipDirecao(icone, texto) {
    const chip = el('div', { class: 'cn-chip-direcao' }, [el('span', { 'aria-hidden': 'true', text: icone }), el('span', { text: texto })]);
    direcoesHud.append(chip);
    setTimeout(() => { chip.classList.add('sumindo'); setTimeout(() => chip.remove(), 450); }, 3500);
  }
  function aplicarDirecoes(texto) {
    const t = semAcento(texto);
    const direcao = [
      [/\b(a esquerda|para a esquerda|lado esquerdo)\b/, '⬅️', 'para a esquerda'],
      [/\b(a direita|para a direita|lado direito)\b/, '➡️', 'para a direita'],
      [/\b(mais perto|para frente|em primeiro plano|se aproximou)\b/, '🔎', 'mais perto'],
      [/\b(ao fundo|mais longe|para tras|se afastou)\b/, '🌄', 'ao fundo'],
    ].find(([regex]) => regex.test(t));
    if (!direcao) return;
    let alvos = [...atores.values()].filter((a) => !a.saindo && mencionado(a.item, texto));
    if (!alvos.length && [...atores.values()].filter((a) => !a.saindo).length === 1) alvos = [...atores.values()].filter((a) => !a.saindo);
    if (!alvos.length) return;
    for (const a of alvos) {
      if (direcao[2] === 'para a esquerda') { a.x = Math.max(260, a.x - 170); orientar(a); }
      else if (direcao[2] === 'para a direita') { a.x = Math.min(MUNDO_L - 260, a.x + 170); orientar(a); }
      else if (direcao[2] === 'mais perto') a.y = Math.min(CHAO_FRENTE, a.y + 58);
      else a.y = Math.max(CHAO_FUNDO, a.y - 58);
    }
    posicionar();
    emitirChipDirecao(direcao[1], `${alvos.map((a) => nomeExibicao(a.item)).join(', ')} ${direcao[2]}`);
  }
  function atualizarCasaNarrada(texto) {
    if (!casaAtual) casaAtual = [...atores.values()].find((a) => !a.saindo && a.item.casa)?.item || null;
    if (!casaAtual) return;
    const t = semAcento(texto);
    const interior = /\b(entrou|entra|abriu|foi para dentro|dentro da casa)\b/.test(t);
    const saiu = /\b(saiu|saia|foi para fora|do lado de fora)\b/.test(t);
    if (!interior && !saiu) return;
    const proximo = interior ? { interior: true, portaAberta: true } : { interior: false, portaAberta: false };
    if (proximo.interior === estadoCasa.interior && proximo.portaAberta === estadoCasa.portaAberta) return;
    if (cena.lugar) fecharPapel();
    trocarLugar(cena.lugar || 'campo', { casa: casaAtual, estadoCasa: proximo, atualizar: true, silencioso: true });
  }

  // ---------- Story starters and new story ----------
  function novaHistoria({ manterCampo = false } = {}) {
    historiaDaDemo = false;
    const digitado = manterCampo ? barra.no.querySelector('.mj-voz-campo').value : '';
    barra.limpar();
    if (digitado) barra.no.querySelector('.mj-voz-campo').value = digitado;
    textoAplicado = '';
    for (const id of [...atores.keys()]) sair(id);
    Object.assign(cena, { lugar: null, hora: 'dia', clima: 'limpo', humor: 'calmo' });
    if (cenarioAtual) {
      const velhas = camadasAtuais; camadasAtuais = []; cenarioAtual = null;
      velhas.forEach((v, i) => {
        if (reduz) { v.no.remove(); return; }
        const a = v.no.animate([{ transform: 'rotateX(0deg)', opacity: 1 }, { transform: 'rotateX(86deg)', opacity: 0 }], { duration: 420, delay: i * 50, easing: 'cubic-bezier(.5,0,.75,0)', fill: 'forwards' });
        a.onfinish = () => v.no.remove();
      });
    }
    abrirPapel();
    mostrarLegenda('', '');
    desenharChips();
  }
  // ---------- Script: text appears and advances ONLY with your voice or the button ----------
  let playerAtual = null;
  let transcriptSessao = '';
  let ultimoDito = '';

  function fecharEscuta() {
    // Stop the SAME recognizer used by the voice bar; Chrome refuses two at once.
    try { barra.desligar(); } catch (_) {}
    ultimoDito = '';
  }

  // Microphone input advances the line when it matches; only newly spoken text counts.
  function alimentarLeitura(finalTxt) {
    const texto = String(finalTxt || '');
    const delta = texto.startsWith(ultimoDito) ? texto.slice(ultimoDito.length) : texto;
    ultimoDito = texto;
    if (delta.trim() && playerAtual) {
      teleModo.textContent = '🎙 Listening to you';
      playerAtual.receberFala(delta);
    }
  }

  // Every script change invalidates the previous session so delayed microphone callbacks cannot alter the new scene.
  let sessaoRoteiro = 0;
  function pararRoteiro() {
    sessaoRoteiro += 1;
    fecharEscuta();
    if (playerAtual) { try { playerAtual.parar(); } catch (_) {} }
    playerAtual = null;
    teleprompter.classList.add('oculto');
  }

  // Showing is not acting: display the line for reading; the scene changes only in `aoConsumir`.
  function aoFrase(frase, indice) {
    const total = playerAtual ? playerAtual.total : 0;
    teleFrase.textContent = frase;
    teleContador.textContent = `line ${indice + 1} of ${total}`;
  }

  // Once speech is recognized, advance the transcript and apply the new passage to the scene.
  function aoConsumir(frase) {
    transcriptSessao = (transcriptSessao + ' ' + frase).trim();
    aoFalar(transcriptSessao);
  }

  function abrirEscuta() {
    ultimoDito = '';
    barra.limpar();                    // Start reading from scratch; earlier speech does not count.
    try { barra.ligar(); } catch (_) {}
  }

  async function iniciarRoteiro(id) {
    const rot = ROTEIROS[id];
    if (!rot) return;
    pararDemo();
    pararRoteiro();
    const minhaSessao = sessaoRoteiro;   // pararRoteiro just incremented the session.
    novaHistoria();
    desenharProntas();
    transcriptSessao = '';
    teleModo.textContent = '🎙 Read the line';
    teleFrase.textContent = '';
    teleContador.textContent = 'Getting ready…';
    teleprompter.classList.remove('oculto');
    await sleep(280);
    if (minhaSessao !== sessaoRoteiro) return;   // Another selection took precedence.
    playerAtual = criarPlayer({
      roteiro: rot,
      aoFrase: (frase, indice) => { if (minhaSessao === sessaoRoteiro) aoFrase(frase, indice); },
      aoConsumir: (frase, indice) => { if (minhaSessao === sessaoRoteiro) aoConsumir(frase, indice); },
      aoFim: () => { teleModo.textContent = '✓ Complete'; teleContador.textContent = 'End of story'; fecharEscuta(); },
    });
    playerAtual.tocar();
    abrirEscuta();
  }

  function alternarModoMinecraft() {
    modoMinecraft = !modoMinecraft;
    try { localStorage.setItem('cn_modo_minecraft', modoMinecraft ? '1' : '0'); } catch (_) {}
    if (modoMinecraft) {
      tela.classList.add('modo-minecraft');
      btMinecraft.classList.add('ativo');
      btMinecraft.querySelector('.cn-txt-mc').textContent = 'Minecraft: ON';
      tocarSomLevelUp({ mudo: !som.ligado });
    } else {
      tela.classList.remove('modo-minecraft');
      btMinecraft.classList.remove('ativo');
      btMinecraft.querySelector('.cn-txt-mc').textContent = 'Minecraft: OFF';
      tocarSomBloco({ mudo: !som.ligado });
    }
    desenharProntas();
    for (const id of atores.keys()) {
      const a = atores.get(id);
      if (!a || a.saindo) continue;
      const d = desenho(a.item, u, a.aparencia, { voxel: modoMinecraft });
      const sprite = a.corpo.querySelector('.cn-sprite');
      if (sprite) {
        sprite.setAttribute('viewBox', `${d.caixa[0]} ${d.caixa[1]} ${d.caixa[2]} ${d.caixa[3]}`);
        sprite.innerHTML = d.svg;
      }
    }
  }

  function alternarFormatoEstudio() {
    const idx = FORMATOS_ESTUDIO.indexOf(modoEstudio ? formatoEstudio : 'off');
    const proximo = FORMATOS_ESTUDIO[(idx + 1) % FORMATOS_ESTUDIO.length];
    if (proximo === 'off') {
      modoEstudio = false;
      btEstudio.classList.remove('ativo');
      btEstudio.querySelector('.cn-txt-estudio').textContent = ROTULOS_ESTUDIO['off'];
      raiz.classList.remove('modo-estudio', 'formato-16-9', 'formato-9-16');
      document.body.classList.remove('modo-estudio', 'formato-16-9', 'formato-9-16');
    } else {
      modoEstudio = true;
      formatoEstudio = proximo;
      btEstudio.classList.add('ativo');
      btEstudio.querySelector('.cn-txt-estudio').textContent = ROTULOS_ESTUDIO[proximo];
      raiz.classList.add('modo-estudio');
      document.body.classList.add('modo-estudio');
      raiz.classList.toggle('formato-16-9', proximo === '16:9');
      raiz.classList.toggle('formato-9-16', proximo === '9:16');
      document.body.classList.toggle('formato-16-9', proximo === '16:9');
      document.body.classList.toggle('formato-9-16', proximo === '9:16');
    }
    medir();
  }

  function selecionarPresetMarca(m) {
    presetAtual = m.id;
    barPresets.querySelectorAll('.cn-btn-preset').forEach((b, i) => {
      b.classList.toggle('ativo', marcasPresets[i].id === m.id);
    });
    desenharProntas();
    if (m.id !== 'livre') {
      pararDemo();
      novaHistoria();
      setTimeout(() => {
        window.cenaNasce.mostrar({
          lugar: m.lugar,
          hora: 'dia',
          clima: 'limpo',
          humor: 'alegre',
          elenco: [['apresentador', 'andando']]
        });
      }, 250);
    }
  }

  let timerBadge = null;
  function emitirBadgeMetrica(icone, texto) {
    clearTimeout(timerBadge);
    badgeMetrica.replaceChildren(el('span', { text: icone }), el('span', { text }));
    badgeMetrica.classList.remove('on');
    void badgeMetrica.offsetWidth;
    badgeMetrica.classList.add('on');
    som.ding();
    timerBadge = setTimeout(() => badgeMetrica.classList.remove('on'), 3600);
  }

  function detectarMetricasDeNegocio(t) {
    const norm = semAcento(t);
    const metricas = [
      { regex: /zero comiss(ao|oes)|sem comiss(ao|oes)/, icone: '⭐', texto: '0% COMMISSION' },
      { regex: /98%|98 por cento|redu(cao|z) de faltas/, icone: '🎯', texto: '98% FEWER ABSENCES' },
      { regex: /80%|80 por cento|economia de nuvem/, icone: '💰', texto: '80% CLOUD SAVINGS' },
      { regex: /garantia de 90 dias|termo legal/, icone: '🛡️', texto: '90-DAY WARRANTY' },
      { regex: /milissegundos|clickhouse/, icone: '⚡', texto: 'MILLISECOND QUERIES' },
      { regex: /logistica 100% automatizada|etiqueta oficial/, icone: '🚚', texto: 'AUTOMATED LOGISTICS' },
    ];
    for (const m of metricas) {
      if (m.regex.test(norm)) {
        emitirBadgeMetrica(m.icone, m.texto);
        break;
      }
    }
  }
  if (modoMinecraft) {
    tela.classList.add('modo-minecraft');
  }

  // ---------- Demo (▶) ----------
  async function esperarJev(sinal) {
    await sleep(140, sinal);
    for (let i = 0; i < 40 && emVoo > 0; i++) await sleep(100, sinal);
  }
  // The demo has its own stop signal. If the person presses the microphone, "New story," or a starter mid-demo,
  // stop cleanly without waiting for the interrupted line to finish.
  let ctlDemo = null;
  function pararDemo() { if (ctlDemo) { const c = ctlDemo; ctlDemo = null; c.abort(); } }
  async function tocar(sinal) {
    pararDemo();
    pararRoteiro();
    const meu = new AbortController();
    ctlDemo = meu;
    const s = typeof AbortSignal.any === 'function' ? AbortSignal.any([sinal, meu.signal]) : sinal;
    try {
      novaHistoria();
      await sleep(1100, s);
      for (const frase of DEMO) {
        await barra.simular(frase, { sinal: s });
        await esperarJev(s);
        await sleep(frase.includes('nevar') || frase.includes('bolo') ? 1900 : 1300, s);
      }
      historiaDaDemo = true;
      barra.dica('Your turn: press the microphone and tell a new story');
    } finally {
      if (ctlDemo === meu) ctlDemo = null;
    }
  }

  // Test-only scene rendering without Jev: cenaNasce.mostrar({ lugar, hora, clima, humor, elenco: [['menina', 'correndo']] })
  window.cenaNasce = {
    mostrar({ lugar = null, hora = 'dia', clima: c = 'limpo', humor = 'calmo', elenco: el2 = [] } = {}) {
      Object.assign(cena, { hora, clima: c, humor });
      if (lugar) { cena.lugar = lugar; fecharPapel(); trocarLugar(lugar, { silencioso: true }); }
      aplicarCeu();
      const ids = el2.map(([id]) => id);
      for (const [id, a] of [...atores.entries()]) {
        if (!ids.includes(id)) {
          a.saindo = false;
          a.el.remove();
          a.tag?.remove();
          atores.delete(id);
        }
      }
      el2.forEach(([id, ac], i) => entrar(id, ac || 'parado', i * 90));
      posicionar();
      descrever();
      desenharChips({}, {});
    },
    estado: () => ({ ...cena, elenco: elenco() }),
    nova: () => { pararRoteiro(); novaHistoria(); },
    roteiro: (id) => iniciarRoteiro(id),
    reproducao: () => ({ estado: playerAtual ? playerAtual.estado() : null, frase: teleFrase.textContent, contador: teleContador.textContent }),
    pararRoteiro: () => pararRoteiro(),
  };

  medir();
  desenharChips();
  aplicarCeu();
  return { tocar };
}
