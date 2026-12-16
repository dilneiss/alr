// Ajudante de Conceitos — durante a aula, quando aparece um termo do glossário que a turma talvez não conheça, surge um cartão 💡 com a explicação.
// Para adaptar: troque o GLOSSARIO (o texto do cartão sai daqui, nunca do Jev) e os roteiros da sua aula ou reunião.
const GLOSSARIO = [
  { id: 'llm', termo: 'LLM', tambem: 'large language model', explica: 'A language model trained on a large amount of text to predict the next word. It powers chatbots.' },
  { id: 'prompt', termo: 'Prompt', tambem: 'written instructions for an AI', explica: 'The instructions you write for an AI. More context and examples usually lead to a better answer.' },
  { id: 'alucinacao', termo: 'Hallucination', tambem: 'the AI invents a detail, price, or fact', explica: 'When an AI states something invented or incorrect with complete confidence.' },
  { id: 'rag', termo: 'RAG', tambem: 'connecting AI to company documents', explica: 'The AI checks your documents, such as a price list or manual, before answering instead of relying only on memory.' },
  { id: 'token', termo: 'Token', tambem: 'a piece of text billed by the AI', explica: 'A piece of text that an AI reads or writes. APIs charge by the token.' },
  { id: 'agente_ia', termo: 'AI agent', tambem: 'AI that carries out tasks on its own', explica: 'An AI that uses tools, such as searching, booking, or messaging, and performs steps to reach a goal.' },
  { id: 'churn', termo: 'Churn', tambem: 'customer cancellations', explica: 'The rate at which customers cancel during a period. If 10 of 100 subscribers leave in a month, churn is 10%.' },
  { id: 'cac', termo: 'CAC', tambem: 'customer acquisition cost', explica: 'Customer acquisition cost: how much you spend on marketing and sales to gain each new customer.' },
  { id: 'ltv', termo: 'LTV', tambem: 'customer lifetime value', explica: 'The revenue a customer brings in over the entire time they stay with you.' },
  { id: 'mvp', termo: 'MVP', tambem: 'minimum viable product', explica: 'Minimum viable product: the simplest version that delivers value and lets you test the idea with real customers.' },
  { id: 'ticket_medio', termo: 'Average order value', tambem: 'average spend per purchase', explica: 'How much each customer spends per purchase on average: revenue divided by the number of sales.' },
  { id: 'funil', termo: 'Sales funnel', tambem: 'steps leading to a purchase', explica: 'The steps between discovering a brand and buying: visit, interest, cart, purchase. It shows where customers drop off.' },
];
const sistema = (texto) => ({ texto, quem: '__sistema', classe: 'sistema' });
const naFrase = (t) => (/^[A-Z]{2,}/.test(t) ? t : t.charAt(0).toLowerCase() + t.slice(1));   // "Alucinação" → "alucinação"; siglas ficam
const termoDe = (resp) => GLOSSARIO.find((g) => g.id === (resp.conceito && resp.conceito.choice));
const novo = (resp) => !!(resp.pode_ser_novo && resp.pode_ser_novo.noul >= 0.5);

export default {
  id: 'ajudante-conceitos',
  titulo: 'Concept Helper',
  emoji: '💡',
  categoria: 'voz',
  ordem: 66,
  resumo: 'In class or in a meeting, when someone drops a term like "RAG" or "churn", a card explaining it shows up right away.',
  descricao: 'After each turn, Jev identifies a glossary term (or none) and decides whether it is new to the class. If someone has already explained it, the card does not appear. Explanations come from your glossary, never from Jev, so nothing is made up.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#eab308', acento2: '#38bdf8' },
  origem: 'Jev Voice (live lesson concept cards)',

  contexto: {
    aula: 'AI and business metrics for small businesses, introductory class for entrepreneurs',
    glossario: GLOSSARIO.map((g) => `${g.termo} (${g.tambem}): ${g.explica}`),
  },

  decisoes: [
    {
      id: 'conceito', tipo: 'choice', papel: 'destaque', titulo: 'Term',
      pergunta: 'Qual termo do glossário a fala atual usa ou descreve? Vale o nome, a sigla, um sinônimo claro ou a descrição da ideia ("a IA inventou um preço" é alucinação). Se a fala usa mais de um termo, escolha o que ainda NÃO foi explicado na conversa (por um cartão 💡 ou por alguém dizendo o que ele é). Escolha "nenhum" se nenhum termo do glossário aparece.',
      opcoes: () => [
        ...GLOSSARIO.map((g) => ({ id: g.id, rotulo: g.termo, icone: '💡', desc: `${g.termo}: ${g.tambem}` })),
        { id: 'nenhum', rotulo: 'None', icone: '·', desc: 'the speech does not use or describe a glossary term' },
      ],
    },
    {
      id: 'pode_ser_novo', tipo: 'noul', papel: 'contador', titulo: 'New terms', rotuloSim: 'new: show', rotuloNao: 'do not show', tom: 'bom', limiar: 0.5,
      pergunta: 'A fala atual usa um termo do glossário que ainda NÃO FOI EXPLICADO nesta conversa? "Explicado" quer dizer: um cartão 💡 sobre ele já apareceu, ou alguém disse o que ele é ("ticket médio é quanto cada cliente gasta…"), inclusive na própria fala atual. Só usar o termo numa frase não é explicar. Regra: SIM sempre que a fala usa um termo do glossário (pelo nome ou pela ideia, como "a IA inventar um preço") que ninguém explicou ainda. NÃO quando o termo já foi explicado, ou quando a fala não usa nenhum termo do glossário.',
    },
  ],

  conversa: {
    skin: 'aula',
    titulo: 'Class 3 · AI and your business metrics',
    subtitulo: 'entrepreneur class · live',
    avatar: '🎓',
    abertura: '💡 Concept Helper is on: new terms get a card with the glossary explanation',
    participantes: {
      professora: { nome: 'Ms. Renata', avatar: '👩🏾‍🏫', lado: 'esq' },
      joana: { nome: 'Joana · student', avatar: '👩🏻‍🦰', lado: 'esq' },
      caio: { nome: 'Caio · student', avatar: '🧑🏽', lado: 'esq' },
    },
    analisar: ['professora', 'joana', 'caio'],
    voce: 'professora',
    escolherQuem: true,
    placeholder: 'Speak as someone in class (e.g. "what is this customer’s LTV?")',
    tituloPlacar: 'In class now',
    selo(resp) {
      const g = termoDe(resp);
      if (!g) return null;
      return novo(resp) ? { texto: g.termo, tom: 'acento', icone: '💡' } : { texto: `${g.termo} · seen`, tom: '', icone: '↺' };
    },
    responder(resp, fala, ctx, estado) {
      const g = termoDe(resp);
      if (!g || !novo(resp)) return null;
      estado.vistos ||= [];
      if (estado.vistos.includes(g.id)) return null;   // o código também não repete cartão
      estado.vistos.push(g.id);
      return sistema(`💡 What is ${naFrase(g.termo)}? ${g.explica}`);
    },
  },

  roteiros: [
    {
      titulo: 'AI in customer service',
      falas: [
        { quem: 'professora', texto: 'Hoje a gente vai ver como colocar um LLM pra responder os clientes da loja.', esperado: { conceito: 'llm', pode_ser_novo: true } },
        { quem: 'joana', texto: 'Mas e se ele inventar um preço que nem existe?', esperado: { conceito: 'alucinacao', pode_ser_novo: true } },
        { quem: 'professora', texto: 'Por isso, no projeto da loja, a gente vai usar RAG.', esperado: { conceito: 'rag', pode_ser_novo: true } },
        { quem: 'caio', texto: 'Professora, e esse tal de token? Gasta muito?', esperado: { conceito: 'token', pode_ser_novo: true } },
        { quem: 'professora', texto: 'Gasta pouco: cada pergunta custa menos de um centavo em tokens.', esperado: { conceito: 'token', pode_ser_novo: false } },
      ],
    },
    {
      titulo: 'Store metrics',
      falas: [
        { quem: 'professora', texto: 'Agora, números. Qual é o CAC de vocês hoje?', esperado: { conceito: 'cac', pode_ser_novo: true } },
        { quem: 'caio', texto: 'A gente gasta uns dois mil por mês em anúncio e entram uns quarenta clientes.', esperado: { conceito: ['cac', 'nenhum'], pode_ser_novo: false } },
        { quem: 'professora', texto: 'Então o CAC é de cinquenta reais. E o churn? Quantos cancelam por mês?', esperado: { conceito: 'churn', pode_ser_novo: true } },
        { quem: 'joana', texto: 'Na minha loja de assinatura de café, uns dez por cento cancelam todo mês.', esperado: { conceito: ['churn', 'nenhum'], pode_ser_novo: false } },
        { quem: 'professora', texto: 'É alto. Antes de investir mais, monta um MVP de clube de fidelidade e testa com vinte clientes.', esperado: { conceito: 'mvp', pode_ser_novo: true } },
      ],
    },
    {
      titulo: 'Explained right away',
      falas: [
        { quem: 'professora', texto: 'Ticket médio é quanto cada cliente gasta por compra, em média. Qual é o de vocês?', esperado: { conceito: 'ticket_medio', pode_ser_novo: false } },
        { quem: 'joana', texto: 'Uns oitenta reais.', esperado: { conceito: ['nenhum', 'ticket_medio'], pode_ser_novo: false } },
        { quem: 'professora', texto: 'E um agente de IA pode mandar a oferta certa pra cada cliente, sozinho.', esperado: { conceito: 'agente_ia', pode_ser_novo: true } },
        { quem: 'caio', texto: 'E o funil? Dá pra ver onde o cliente desiste?', esperado: { conceito: 'funil', pode_ser_novo: true } },
        { quem: 'professora', texto: 'Dá, sim. E é isso que a gente monta na próxima aula.', esperado: { conceito: 'nenhum', pode_ser_novo: false } },
      ],
    },
  ],
};
