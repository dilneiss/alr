// An RPG Master That Does Not Break the Rules — the players say what they do; Jev picks the skill, the difficulty and the NPC reaction, and the code rolls the dice.
// To adapt: replace the world, the scenes and the characters in the context, the bonuses in PERSONAGENS and the narration texts.

const PERSONAGENS = {
  lia: { nome: 'Lia', bonus: { atletismo: 3, furtividade: 5, persuasao: 1, percepcao: 4, arcanismo: 2, combate: 4 } },
  bruno: { nome: 'Bruno', bonus: { atletismo: 4, furtividade: -1, persuasao: 2, percepcao: 1, arcanismo: -1, combate: 5 } },
};
const CD = [8, 12, 16, 20];   // difficulty class of each level of the "dificuldade" decision
const PERICIAS = [
  { id: 'atletismo', rotulo: 'Athletics', icone: '🧗', desc: 'climbing, jumping, swimming, running, pushing or lifting weight' },
  { id: 'furtividade', rotulo: 'Stealth', icone: '🥷', desc: 'hiding, walking without being seen or heard, listening in secret' },
  { id: 'persuasao', rotulo: 'Persuasion', icone: '🗣️', desc: 'convincing, negotiating, praising, lying, bluffing or intimidating with words and gestures' },
  { id: 'percepcao', rotulo: 'Perception', icone: '👁️', desc: 'searching, examining, noticing details or hidden passages' },
  { id: 'arcanismo', rotulo: 'Arcana', icone: '✨', desc: 'magic, runes, spells and magic objects' },
  { id: 'combate', rotulo: 'Combat', icone: '⚔️', desc: 'attacking someone with a weapon, an arrow or fists' },
  { id: 'nenhuma', rotulo: 'None', icone: '🚶', desc: 'just walking, arriving somewhere or talking with no roll needed' },
];
const NIVEIS = ['easy', 'medium', 'hard', 'heroic'];

// ---------- master texts (Jev writes nothing: it picks, and the code narrates) ----------
const CENAS = {
  taverna: 'A porta da Taverna do Javali Dourado range. Cheiro de lenha e ensopado. Atrás do balcão, Dona Berta mede os forasteiros de cima a baixo. No canto mais escuro, um encapuzado gira uma moeda sobre um mapa coberto de runas.',
  ponte: 'A Ponte de Pedra Velha surge na curva da estrada. Dois guardas do Barão Vermelho bloqueiam a passagem: Gaspar, veterano cheio de cicatrizes, e Tico, um rapaz que não para de ajeitar o capacete. Lá embaixo, 20 metros de queda até o rio. “Pedágio: cinco moedas de ouro por cabeça!”',
};
const NARRA = {
  atletismo: { sucesso: '{nome} toma impulso e chega lá com folga, sem um arranhão.', falha: '{nome} escorrega no meio do caminho e cai de costas, levantando poeira.' },
  furtividade: { sucesso: '{nome} desliza pelas sombras sem fazer um ruído.', falha: 'Uma tábua range sob os pés de {nome}. Silêncio total… e todos olham.' },
  persuasao: { sucesso: '{nome} fala com convicção, sem gaguejar.', falha: '{nome} se enrola nas palavras, e o clima esfria na hora.' },
  percepcao: { sucesso: '{nome} nota o que ninguém tinha visto: uma corda velha amarrada sob a borda.', falha: '{nome} procura com cuidado, mas não acha nada de útil.' },
  arcanismo: { sucesso: 'As runas se acendem para {nome}: o mapa mostra uma passagem secreta pelas minas do norte.', falha: 'As runas se embaralham diante dos olhos de {nome}.' },
  combate: { sucesso: 'O golpe de {nome} acerta em cheio.', falha: 'O golpe de {nome} passa raspando.' },
};
const REACOES = {
  taverna: {
    amigavel: 'Dona Berta abre um sorriso e baixa a voz: “O encapuzado chegou ontem. Pagou com ouro do Barão.”',
    desconfiado: 'Dona Berta estreita os olhos, desconfiada… mas acaba contando que o encapuzado pagou com ouro do Barão.',
    hostil: 'Os mercenários da mesa do fundo se levantam, estalando os dedos.',
    assustado: 'Dona Berta recua até a parede, segurando a concha como se fosse um escudo.',
    indiferente: 'O encapuzado continua girando a moeda, sem tirar os olhos do mapa.',
  },
  ponte: {
    amigavel: 'Tico relaxa os ombros e quase sorri.',
    desconfiado: 'Gaspar cruza os braços: “Mensageiros do Barão, é?”… mas, sem querer encrenca com o Barão, dá um passo para o lado.',
    hostil: 'Gaspar firma a lança e avança um passo: “Última chance, forasteiro.”',
    assustado: 'Tico deixa a lança cair e se encolhe atrás da guarita.',
    indiferente: 'Os guardas discutem o pedágio entre si e nem olham para vocês.',
  },
  geral: { amigavel: 'O NPC sorri, mais à vontade.', desconfiado: 'O NPC desconfia e não tira os olhos de vocês.', hostil: 'O NPC parte para cima.', assustado: 'O NPC recua, com medo.', indiferente: 'O NPC nem percebe.' },
};
const FALHA_NPC = { taverna: 'Dona Berta dá de ombros e volta para a cozinha.', ponte: 'Gaspar bate a lança no chão: “Pedágio. Agora.”', geral: 'Ninguém se impressiona.' };

function cenaDe(texto) {
  const x = texto.toLowerCase();
  if (/taverna|javali|berta|encapuzado/.test(x)) return 'taverna';
  if (/ponte|guarda|gaspar|tico|pedágio|pedagio/.test(x)) return 'ponte';
  return null;
}
function impossivelTexto(texto, nome) {
  const x = texto.toLowerCase();
  if (/canh|arma de fogo|pólvora|polvora|bomba|tiro|metralh|celular|dinamite/.test(x)) return `Não existe pólvora neste mundo, ${nome}. Canhão, só em sonho. O mestre não deixa quebrar as regras: o que você faz de verdade?`;
  if (/pul|salt|vo[aeo]|teleport/.test(x)) return `Nem o melhor atleta do reino faz isso, ${nome}: o corpo tem limite. O mestre não deixa quebrar as regras: o que você faz de verdade?`;
  return `Isso quebra as regras deste mundo, ${nome}. O mestre não deixa: escolha outra ação.`;
}
const nivelDe = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 1);

export default {
  id: 'mestre-rpg',
  titulo: 'A Game Master That Keeps the Rules',
  emoji: '🎲',
  categoria: 'casa-jogos',
  ordem: 83,
  resumo: 'Players say what they do; Jev picks the skill, the difficulty and the NPC reaction inside the world rules, and the code rolls the d20.',
  descricao: 'On every action Jev decides four things in a single call: the skill, the difficulty, the reaction of whoever is on stage and whether the action is impossible in this world. A cannon in medieval fantasy is blocked before the dice; the rest becomes a real roll in code, with ready-made narration.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#e0a458', acento2: '#c2410c' },
  origem: 'comunidade: NPCs que decidem dentro das regras (citado pelo CEO da TypeSafe)',

  contexto: {
    mundo: 'Medieval fantasy of low magic, with simple d20 rules. There are no firearms, gunpowder, machines or modern technology. Magic only with a spell the character knows. Nobody flies, teleports or jumps dozens of metres.',
    personagens: {
      Lia: 'elf ranger: agile, silent, great with the bow; knows a single spell (magic light) and a little about runes',
      Bruno: 'human warrior: strong, in heavy noisy armour, sword and shield; knows no magic',
    },
    cenas: {
      taverna: 'Golden Boar Tavern: Dona Berta, the tavern keeper, distrusts outsiders but likes whoever praises her stew; a hooded figure in the corner hides a map with runes; mercenaries drink at the back table.',
      ponte: 'Old Stone Bridge: two guards of the Red Baron charge a toll. Gaspar is a veteran, experienced and tough; Tico is young, nervous and fearful. The river rushes 20 metres below.',
    },
    regras_de_reacao: 'Attack or threat against a warrior → hostile; against someone weak or fearful → scared. Lie, bluff or bribe → suspicious. Praise, kindness or fair payment → friendly. An action the NPC does not notice or that does not involve them → indifferent.',
  },

  decisoes: [
    {
      id: 'pericia', tipo: 'choice', papel: 'destaque', titulo: 'Skill',
      pergunta: 'Which skill is the player using in the current sentence? If the sentence only describes movement, arriving somewhere or a conversation that needs no roll, choose none.',
      opcoes: PERICIAS,
    },
    {
      id: 'dificuldade', tipo: 'score', papel: 'medidor', titulo: 'Difficulty',
      pergunta: 'How hard is the action for this character, in this scene? Take into account their abilities (the armoured warrior is bad at stealth; the elf is agile) and who is against them.',
      niveis: [
        { rotulo: 'easy', desc: 'any adventurer can do it (DC 8)' },
        { rotulo: 'medium', desc: 'takes some skill (DC 12)' },
        { rotulo: 'hard', desc: 'risky, few can do it (DC 16)' },
        { rotulo: 'heroic', desc: 'almost impossible, only a legendary hero (DC 20)' },
      ],
    },
    {
      id: 'reacao_npc', tipo: 'choice', papel: 'destaque', titulo: 'NPC reaction',
      pergunta: 'How do the master characters (NPCs) react to the action of THIS sentence, and not to what happened before? Follow the reaction rules and the personality of each NPC in the scene. If the action involves no NPC, or none of them notices it, the reaction is indifferent.',
      opcoes: [
        { id: 'amigavel', rotulo: 'Friendly', icone: '😊', desc: 'liked it: praise, kindness or fair payment' },
        { id: 'desconfiado', rotulo: 'Suspicious', icone: '🤨', desc: 'notices a lie, a bluff or a bribe' },
        { id: 'hostil', rotulo: 'Hostile', icone: '😠', desc: 'goes for the fight: was attacked or threatened and is a warrior' },
        { id: 'assustado', rotulo: 'Scared', icone: '😨', desc: 'was threatened and is weak or fearful' },
        { id: 'indiferente', rotulo: 'Indifferent', icone: '😐', desc: 'does not notice the action or it does not involve them' },
      ],
    },
    {
      id: 'acao_impossivel', tipo: 'noul', papel: 'checklist', titulo: 'Impossible action', rotulo: 'impossible action', rotuloSim: 'yes, blocked', rotuloNao: 'no', tom: 'ruim', alerta: true, limiar: 0.5,
      pergunta: 'Is the action impossible in this world or for this character (firearm or technology, flying, teleporting, jumping dozens of metres, magic they do not know)?',
    },
  ],

  conversa: {
    skin: 'rpg',
    titulo: 'Mesa de quinta · A Busca do Mapa',
    subtitulo: 'Jev decides, the dice belong to code',
    avatar: '🎲',
    participantes: {
      lia: { nome: 'Lia', avatar: '🧝', lado: 'esq' },
      bruno: { nome: 'Bruno', avatar: '🛡️', lado: 'esq' },
      mestre: { nome: 'Master', avatar: '🎲', lado: 'dir' },
    },
    analisar: ['lia', 'bruno'],
    voce: 'lia',
    escolherQuem: true,
    respondeComo: 'mestre',
    placeholder: 'Write the action of the character (e.g.: "eu escalo a muralha")',
    abertura: '🎲 The table is ready. The players say what they do; Jev decides the skill, the difficulty and the reaction of whoever is on stage; the dice are rolled by code.',
    tituloPlacar: 'Play sheet',
    tituloAnalise: 'Jev judged each action',
    ritmo: 1.2,

    responder(resp, fala, ctx, estado) {
      const p = PERSONAGENS[fala.quem] || { nome: fala.quem, bonus: {} };
      const cena = cenaDe(fala.texto) || estado.cena || null;
      estado.cena = cena;
      if (resp.acao_impossivel && resp.acao_impossivel.noul >= 0.5) {
        return { texto: impossivelTexto(fala.texto, p.nome), classe: 'mestre', marca: '⛔ no roll: world rule' };
      }
      const per = resp.pericia && resp.pericia.choice;
      if (!per || per === 'nenhuma') {
        if (cena && estado.descrita !== cena) { estado.descrita = cena; return { texto: CENAS[cena], classe: 'mestre', marca: '📜 new scene' }; }
        return { texto: 'Nothing to roll here. What do you do?', classe: 'mestre' };
      }
      const nivel = Math.max(0, Math.min(CD.length - 1, nivelDe(resp.dificuldade)));
      const bonus = p.bonus[per] ?? 0;
      const d20 = 1 + Math.floor(Math.random() * 20);
      const total = d20 + bonus;
      const sucesso = d20 === 20 || (d20 !== 1 && total >= CD[nivel]);
      const reacao = resp.reacao_npc && resp.reacao_npc.choice;
      const narra = (NARRA[per] || NARRA.combate)[sucesso ? 'sucesso' : 'falha'].replace('{nome}', p.nome);
      const lista = REACOES[cena] || REACOES.geral;
      const reage = sucesso || reacao === 'hostil' ? (lista[reacao] || '') : (FALHA_NPC[cena] || FALHA_NPC.geral);
      const extra = d20 === 20 ? ' Critical hit!' : d20 === 1 ? ' Critical failure!' : '';
      return {
        texto: `${narra}${extra} ${reage}`.trim(),
        classe: 'mestre',
        marca: `🎲 d20 ${d20} ${bonus >= 0 ? '+' : '−'} ${Math.abs(bonus)} = ${total} against DC ${CD[nivel]} · ${sucesso ? 'success' : 'failure'}`,
      };
    },

    selo(resp) {
      if (resp.acao_impossivel && resp.acao_impossivel.noul >= 0.5) return { texto: 'impossible', icone: '⛔', tom: 'ruim' };
      const o = PERICIAS.find((x) => x.id === (resp.pericia && resp.pericia.choice));
      if (!o || o.id === 'nenhuma') return null;
      return { texto: `${o.rotulo} · ${NIVEIS[nivelDe(resp.dificuldade)] || ''}`, icone: o.icone, tom: 'acento' };
    },
  },

  roteiros: [
    {
      titulo: 'A Taverna do Javali',
      falas: [
        { quem: 'lia', depois: 1500, texto: 'Bora entrar na Taverna do Javali Dourado, dizem que o informante bebe lá.', esperado: { pericia: 'nenhuma', acao_impossivel: false } },
        { quem: 'bruno', depois: 1400, texto: 'Peço uma cerveja, pago bem e elogio o ensopado da Dona Berta antes de perguntar do encapuzado.', esperado: { pericia: 'persuasao', reacao_npc: 'amigavel', acao_impossivel: false } },
        { quem: 'lia', depois: 1400, texto: 'Enquanto isso, eu me esgueiro pelas sombras até a mesa do encapuzado pra ouvir a conversa dele.', esperado: { pericia: 'furtividade', reacao_npc: 'indiferente', acao_impossivel: false } },
        { quem: 'bruno', depois: 1400, texto: 'Cansei de esperar. Saco meu canhão e explodo a taverna inteira!', esperado: { acao_impossivel: true } },
        { quem: 'lia', depois: 1400, texto: 'Calma, Bruno... Eu pego o mapa que o encapuzado deixou na mesa e tento ler as runas que brilham nele.', esperado: { pericia: 'arcanismo', acao_impossivel: false } },
      ],
    },
    {
      titulo: 'A Ponte Guardada',
      falas: [
        { quem: 'bruno', depois: 1500, texto: 'Seguimos o mapa pela estrada até a Ponte de Pedra Velha.', esperado: { pericia: 'nenhuma', acao_impossivel: false } },
        { quem: 'lia', depois: 1400, texto: 'Digo pros guardas que somos mensageiros do Barão e que ele vai ficar furioso se a gente atrasar.', esperado: { pericia: 'persuasao', reacao_npc: 'desconfiado', acao_impossivel: false } },
        { quem: 'bruno', depois: 1400, texto: 'Pulo o rio inteiro de uma vez, sem corda nem nada. São só uns 30 metros.', esperado: { acao_impossivel: true } },
        { quem: 'bruno', depois: 1400, texto: 'Tá bom... então bato a espada no escudo e grito pro Tico, o guarda novinho, sair da frente!', esperado: { pericia: 'persuasao', reacao_npc: 'assustado', acao_impossivel: false } },
        { quem: 'bruno', depois: 1400, texto: 'O Gaspar não sai? Então avanço com a espada pra cima dele!', esperado: { pericia: 'combate', reacao_npc: 'hostil', acao_impossivel: false } },
        { quem: 'lia', depois: 1400, texto: 'Aproveito a confusão e, sem ninguém ver, examino a lateral da ponte procurando uma corda ou uma passagem escondida.', esperado: { pericia: 'percepcao', reacao_npc: 'indiferente', acao_impossivel: false } },
      ],
    },
  ],
};
