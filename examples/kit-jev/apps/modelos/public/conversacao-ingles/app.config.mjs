// English Conversation — on every student turn (in English), Jev estimates the level, points out the main mistake and checks whether they answered.
// To adapt: replace the question bank (PASSOS: the same subject in 3 versions, one per level band) and the tips (DICAS).

// question bank: each step is a subject; the 3 versions ask the SAME thing, simpler or richer
const PASSOS = [
  { assunto: 'trabalho', A: 'Nice! What is your job?', B: 'Nice! What do you do for a living? Do you like it?', C: "Nice! What do you do for a living, and what's the most rewarding part of it?" },
  { assunto: 'comida', A: 'Do you like to cook? What do you cook?', B: 'Do you cook at home? What do you usually make?', C: 'How would you describe your cooking habits these days?' },
  { assunto: 'viagem', A: 'Do you like to travel? Tell me about a trip.', B: "What's the best trip you've ever taken?", C: 'Tell me about a memorable trip. What made it special?' },
  { assunto: 'planos', A: 'What are your plans for next weekend?', B: 'What are you planning to do next weekend?', C: 'Have you got anything planned for next weekend?' },
];
const ABERTURA = 'Hi! 😊 What did you do last weekend?';
const ABERTURA_SIMPLES = 'What did you do on Saturday and Sunday?';
const FIM = "Great chat! 👏 That's all for today. See you next time!";
const FAIXA = (n) => (n <= 1 ? 'A' : n === 2 ? 'B' : 'C');
const NOME_FAIXA = { A: 'A1–A2', B: 'B1', C: 'B2–C1' };
// tips in plain language: our text, chosen by the mistake Jev pointed out
const DICAS = {
  tempo_verbal: '💡 Verb tense: for what already happened, use the past ("I went", not "I go"); with "since" and "for", use "I have worked".',
  preposicao: '💡 Preposition: "arrive at the airport", "depend on", "married to", "on the weekend".',
  ordem_palavras: '💡 Word order: "I like pizza very much", "a red car", "I always wake up early".',
  vocabulario: '💡 Vocabulary: watch out for false friends. "Pretend" means to fake something (to intend = "intend"); "sympathetic" means caring (friendly = "nice").',
  nenhum: '✅ No important mistake in this turn. Well done!',
};
const nivelDe = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 1);

export default {
  id: 'conversacao-ingles',
  titulo: 'English Conversation',
  emoji: '🗣️',
  categoria: 'educacao',
  ordem: 72,
  resumo: 'The student chats in English and, at every turn, sees the estimated level, the main mistake and the next question at the right level.',
  descricao: 'On every turn Jev estimates the level (A1 to C1), picks the most important mistake from a closed list and checks whether the student answered the question. The app uses that to choose the next question from a bank arranged by level, or to repeat the same one in a simpler way. English is the language where Jev is strongest.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#d62839', acento2: '#3a6ea5' },
  origem: 'IDEIAS-100-APPS #72 — the level, the typical mistake and the next question from the script',

  contexto: {
    aluno: 'Brazilian adult practicing English conversation',
    formato: 'short conversation about everyday life: weekend, work, food, travel and plans',
    criterio: 'judge only the student English: grammar, vocabulary and sentence length; the subject does not matter',
  },

  decisoes: [
    {
      id: 'nivel', tipo: 'score', papel: 'medidor', titulo: 'Estimated level (CEFR)', inverter: true,
      pergunta: 'From the English in this student turn, what is their level on the Common European Framework (CEFR)? Judge grammar, vocabulary and sentence length, not the subject.',
      niveis: [
        { rotulo: 'A1', desc: 'isolated words or very short memorized sentences, with basic mistakes' },
        { rotulo: 'A2', desc: 'simple sentences about routine and the past, linked with and/but, basic vocabulary' },
        { rotulo: 'B1', desc: 'sentences linked with because/when/so, tells about experiences and gives simple opinions' },
        { rotulo: 'B2', desc: 'long, varied sentences, compound tenses, explains in detail' },
        { rotulo: 'C1', desc: 'rich, idiomatic vocabulary, complex structures, fluent and precise' },
      ],
    },
    {
      id: 'erro', tipo: 'choice', papel: 'destaque', titulo: 'Erro principal',
      pergunta: 'What is the MOST important English mistake in this student turn? If there is no relevant mistake, choose "none".',
      opcoes: [
        { id: 'tempo_verbal', rotulo: 'Verb tense', icone: '⏳', tom: 'medio', desc: 'verb in the wrong tense or form: "yesterday I go", "I have went", "since 2019 I work", "I am work"' },
        { id: 'preposicao', rotulo: 'Preposition', icone: '📍', tom: 'medio', desc: 'wrong or missing preposition: "arrived in the airport", "depend of", "married with", "in the weekend"' },
        { id: 'ordem_palavras', rotulo: 'Word order', icone: '🔀', tom: 'medio', desc: 'words out of order: "I like very much pizza", "a car red", "always I wake up"' },
        { id: 'vocabulario', rotulo: 'Vocabulary', icone: '📖', tom: 'medio', desc: 'wrong word or false friend: "pretend" meaning to intend, "sympathetic" meaning friendly, "make a party", "push" meaning to pull' },
        { id: 'nenhum', rotulo: 'None', icone: '✅', tom: 'bom', desc: 'the turn has no relevant mistake' },
      ],
    },
    {
      id: 'respondeu_a_pergunta', tipo: 'noul', papel: 'contador', titulo: 'Answers to the question', rotuloSim: 'answered', rotuloNao: 'did not answer', tom: 'bom',
      pergunta: 'Does the student turn ANSWER the last question from the tutor, that is, does it give the information that was asked (even with English mistakes)? Saying they did not understand, asking to repeat, changing the subject or talking about something else = no.',
    },
  ],

  conversa: {
    skin: 'chat-site',
    titulo: 'Conversation Practice',
    subtitulo: 'answer in English · Jev picks the next question',
    avatar: '🗣️',
    participantes: {
      tutor: { nome: 'Tutor', avatar: '🧑‍🏫', lado: 'esq' },
      aluno: { nome: 'You (student)', avatar: '🙂', lado: 'dir' },
    },
    analisar: ['aluno'],
    voce: 'aluno',
    respondeComo: 'tutor',
    ritmo: 2,
    placeholder: 'Write in English (e.g. "I went to the park with my dog")',
    abertura: '🇬🇧 Answer in English. On every turn, Jev estimates your level, points out the main mistake and picks the next question.',
    tituloPlacar: 'Your English, turn by turn',
    // plain-language tip (by mistake) + next question in English (by level), or the same question in a simpler way
    responder(resp, fala, ctx, estado) {
      estado.passo = estado.passo || 0;
      const faixa = FAIXA(nivelDe(resp.nivel));
      const respondeu = !resp.respondeu_a_pergunta || resp.respondeu_a_pergunta.noul >= 0.5;
      if (!respondeu) {
        const atual = estado.passo === 0 ? ABERTURA_SIMPLES : PASSOS[estado.passo - 1].A;
        return [
          { texto: '🤔 Did not answer the question: the tutor repeats it in a simpler way.', quem: '__sistema', classe: 'sistema' },
          { texto: `No problem! Let me ask in a simpler way: ${atual}`, marca: 'same question, simpler' },
        ];
      }
      const dica = { texto: DICAS[resp.erro && resp.erro.choice] || DICAS.nenhum, quem: '__sistema', classe: 'sistema' };
      if (estado.passo >= PASSOS.length) return [dica, FIM];
      const p = PASSOS[estado.passo++];
      return [dica, { texto: p[faixa], marca: `question ${NOME_FAIXA[faixa]}` }];
    },
  },

  roteiros: [
    {
      titulo: 'Beginner student',
      falas: [
        { quem: 'tutor', fixa: true, texto: ABERTURA },
        { quem: 'aluno', texto: 'Last weekend I go to the beach with my family and we eat fish.', esperado: { nivel: [0, 1], erro: 'tempo_verbal', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: 'I work in a bank. I like very much my job because my colleagues are nice.', esperado: { nivel: [1, 2], erro: 'ordem_palavras', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: "Sorry, I don't understand the question.", esperado: { erro: 'nenhum', respondeu_a_pergunta: false } },
        { quem: 'aluno', texto: 'Yes, I cook in the weekends. My favorite food is lasagna.', esperado: { nivel: [0, 1], erro: 'preposicao', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: 'I want to visit Canada. I pretend to go there next year with my wife.', esperado: { nivel: [0, 1, 2], erro: 'vocabulario', respondeu_a_pergunta: true } },
      ],
    },
    {
      titulo: 'Intermediate student',
      falas: [
        { quem: 'tutor', fixa: true, texto: ABERTURA },
        { quem: 'aluno', texto: "I went to a friend's birthday party on Saturday. We danced until 2 a.m., so I was exhausted on Sunday.", esperado: { nivel: [2, 3], erro: 'nenhum', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: "I'm a nurse at a public hospital. I love helping people, but the night shifts are hard and I depend of coffee to survive.", esperado: { nivel: [2, 3], erro: 'preposicao', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: "Honestly, I'm not much of a cook. I usually grab something on my way home, although I've been trying to meal-prep on Sundays.", esperado: { nivel: [3, 4], erro: 'nenhum', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: 'My best trip was to Chile last year with my sister. She is very sympathetic, she talked to everybody, so we made a lot of friends there.', esperado: { nivel: [2, 3], erro: 'vocabulario', respondeu_a_pergunta: true } },
        { quem: 'aluno', texto: "I'm going to visit my parents in Minas. Always I visit them when I have a long weekend.", esperado: { nivel: [1, 2], erro: 'ordem_palavras', respondeu_a_pergunta: true } },
      ],
    },
  ],
};
