// Live Fallacy Detector — labels each statement's fallacy from a closed list and measures argument strength.
// To adapt: replace the topic and speakers in the scripts; edit FALACIAS to change the available fallacies.
const FALACIAS = [
  { id: 'ad_hominem', rotulo: 'Ad hominem', icone: '🎯', desc: 'attacks WHO is making the argument (their role, age, education, interests, or character) instead of addressing the argument: "you cannot talk about the menu if you cannot even cook"' },
  { id: 'espantalho', rotulo: 'Straw man', icone: '🧟', desc: 'distorts or exaggerates what the other person SAID and argues against that distorted version, often as a question: "he wants less sugar? so he wants to ban dessert?"' },
  { id: 'falsa_dicotomia', rotulo: 'False dilemma', icone: '⚖️', desc: 'offers only two choices when more exist: "either we open on Sunday or the store closes"' },
  { id: 'apelo_autoridade', rotulo: 'Appeal to authority', icone: '🎓', desc: 'uses a famous or important person’s opinion as proof without supporting evidence: "a famous actor wears these shoes, so they must be the best"' },
  { id: 'ladeira_escorregadia', rotulo: 'Slippery slope', icone: '🛝', desc: 'claims one first step will cause a chain of extreme consequences without proving each link: "if dogs are allowed, tomorrow the office will be a zoo"' },
  { id: 'generalizacao_apressada', rotulo: 'Hasty generalization', icone: '🔍', desc: 'draws a conclusion about everyone from one or a few cases: "two customers complained, so the product is bad"' },
  { id: 'apelo_popularidade', rotulo: 'Appeal to popularity', icone: '👥', desc: 'uses "everyone does or thinks this" as proof: "everyone already uses this app, so it is safe"' },
  { id: 'falsa_causa', rotulo: 'False cause', icone: '🔗', desc: 'concludes that A caused B only because B followed or happened alongside A: "we changed the logo and revenue rose, so the logo caused it"' },
  { id: 'tu_quoque', rotulo: 'Tu quoque', icone: '🪞', desc: 'answers criticism by saying the other person does the same, without addressing the point: "you complain that I am late, but you are late too"' },
  { id: 'nenhuma', rotulo: 'No fallacy', icone: '✅', desc: 'there is no fallacy: the claim is supported by evidence or sound reasoning, or it is an opinion, question, agreement, or report' },
];
const LIMIAR = 0.5;
const nivelDe = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 0);

export default {
  id: 'detector-falacias',
  titulo: 'Live Fallacy Detector',
  emoji: '🥊',
  categoria: 'voz',
  ordem: 65,
  resumo: 'In a live debate, every statement gets the name of the fallacy it commits (or none) and a score for how strong the argument is.',
  descricao: 'Jev chooses from a closed list of nine fallacies (plus "no fallacy") and scores each argument on a four-level scale. Because it selects only from the list, it cannot invent a fallacy label; claims backed by real evidence can score as strong arguments.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#f43f5e', acento2: '#a855f7' },
  origem: 'Jev Voice (live debate fallacy detector)',

  contexto: {
    evento: 'internal debate at fictional Vértice Logistics about workplace policies',
    regra: 'Disagreement is not a fallacy, and an opinion without an argument is not one either. Identify a fallacy only when a statement reaches its conclusion through faulty reasoning.',
  },

  decisoes: [
    {
      id: 'falacia', tipo: 'choice', papel: 'destaque', titulo: 'Fallacy',
      pergunta: 'Which fallacy, if any, does the current statement use? Judge its REASONING MOVE and use earlier conversation only as context (for a straw man or tu quoque, compare it with what the other person said). Choose "no fallacy" when the statement offers sound evidence or reasoning, or is only an opinion, question, agreement, or report. Disagreement is not a fallacy.',
      opcoes: FALACIAS,
    },
    {
      id: 'forca_argumento', tipo: 'score', papel: 'medidor', titulo: 'Argument strength',
      pergunta: 'How strong is the argument in the current statement, based on its reasoning? Fallacies, personal attacks, and provocation are weak; plausible reasoning without evidence is reasonable; concrete evidence, a test, or clear logic is strong.',
      niveis: [
        { rotulo: 'No argument', desc: 'only an attack, provocation, or unsupported opinion' },
        { rotulo: 'Weak', desc: 'the reasoning is fallacious or does not support the conclusion' },
        { rotulo: 'Reasonable', desc: 'plausible reasoning without evidence' },
        { rotulo: 'Strong', desc: 'concrete evidence, a test, or clear logic supports the conclusion' },
      ],
    },
  ],

  conversa: {
    skin: 'debate',
    titulo: 'Debate: workplace policies',
    subtitulo: 'Vértice Logistics · internal stream',
    avatar: '🥊',
    abertura: '🥊 Detector on: Jev reviews each debater’s statement',
    participantes: {
      mediadora: { nome: 'Lúcia · moderator', avatar: '🎙️', lado: 'esq' },
      marina: { nome: 'Marina · in favor', avatar: '👩🏻', lado: 'esq' },
      otavio: { nome: 'Otávio · against', avatar: '👨🏽', lado: 'dir' },
    },
    analisar: ['marina', 'otavio'],
    voce: 'marina',
    escolherQuem: true,
    placeholder: 'Make an argument as Marina or Otávio (e.g., "everyone uses it, so it must be good")',
    tituloPlacar: 'Current debate',
    selo(resp) {
      const a = resp.falacia;
      const f = FALACIAS.find((x) => x.id === (a && a.choice));
      if (f && f.id !== 'nenhuma' && a.probabilities[a.choice] >= LIMIAR) return { texto: f.rotulo, tom: 'ruim', icone: '⚠️' };
      if (nivelDe(resp.forca_argumento) >= 3) return { texto: 'strong argument', tom: 'bom', icone: '💪' };
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Four-day workweek',
      falas: [
        { quem: 'mediadora', texto: 'Tema de hoje: a empresa deve testar a semana de quatro dias? Marina, você começa.' },
        { quem: 'marina', texto: 'Num piloto com sessenta empresas, a produtividade se manteve e os pedidos de demissão caíram. Vale testar com um time aqui.', esperado: { falacia: 'nenhuma', forca_argumento: [2, 3] } },
        { quem: 'otavio', texto: 'Então você quer que a gente trabalhe só quando tiver vontade, é isso?', esperado: { falacia: 'espantalho', forca_argumento: [0, 1] } },
        { quem: 'marina', texto: 'Você só é contra porque é gerente e tem medo de perder o controle do time.', esperado: { falacia: 'ad_hominem', forca_argumento: [0, 1] } },
        { quem: 'otavio', texto: 'Hoje é a sexta livre. Daqui a pouco pedem a quinta, e no fim ninguém trabalha mais.', esperado: { falacia: 'ladeira_escorregadia', forca_argumento: [0, 1] } },
      ],
    },
    {
      titulo: 'Return to the office',
      falas: [
        { quem: 'mediadora', texto: 'Próximo tema: voltar ao escritório cinco dias por semana.' },
        { quem: 'otavio', texto: 'Todas as grandes empresas já voltaram pro presencial. Se todo mundo está fazendo, é porque funciona.', esperado: { falacia: 'apelo_popularidade', forca_argumento: [0, 1] } },
        { quem: 'marina', texto: 'Meu cunhado e um colega dele voltaram e odiaram. Ou seja: ninguém gosta de escritório.', esperado: { falacia: 'generalizacao_apressada', forca_argumento: [0, 1] } },
        { quem: 'otavio', texto: 'Ou a equipe volta pro escritório, ou a cultura da empresa acaba.', esperado: { falacia: 'falsa_dicotomia', forca_argumento: [0, 1] } },
        { quem: 'marina', texto: 'Desde que liberamos o home office, as vendas subiram 20%. Foi o home office que fez a gente vender mais.', esperado: { falacia: 'falsa_causa', forca_argumento: [0, 1] } },
      ],
    },
    {
      titulo: 'AI in customer support',
      falas: [
        { quem: 'mediadora', texto: 'Último bloco: usar IA no atendimento ao cliente.' },
        { quem: 'marina', texto: 'Um empresário famoso da moda disse que IA no atendimento é o futuro. Pra mim, isso basta.', esperado: { falacia: 'apelo_autoridade', forca_argumento: [0, 1] } },
        { quem: 'otavio', texto: 'Você critica atendimento lento, mas a sua equipe também leva dois dias pra responder e-mail.', esperado: { falacia: 'tu_quoque', forca_argumento: [0, 1] } },
        { quem: 'marina', texto: 'No nosso teste, a IA resolveu 62% dos chamados simples, e a espera caiu de nove para dois minutos.', esperado: { falacia: 'nenhuma', forca_argumento: [2, 3] } },
        { quem: 'otavio', texto: 'Concordo nos chamados simples. Mas reclamação séria precisa de alguém com poder pra resolver, então eu deixaria com uma pessoa.', esperado: { falacia: 'nenhuma', forca_argumento: [2, 3] } },
      ],
    },
  ],
};
