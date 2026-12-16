// Call Auditor — Jev checks each turn against the sales script and reads the customer's response (objection and interest).
// To adapt: change the sales-script ITEMS, market objections, TIPS, and sample calls.
const ITENS = ['apresentou_empresa', 'avisou_gravacao', 'perguntou_necessidade', 'perguntou_orcamento', 'explicou_garantia', 'combinou_proximo_passo'];
const CURTO = { apresentou_empresa: 'company introduction', avisou_gravacao: 'recording notice', perguntou_necessidade: 'needs assessment', perguntou_orcamento: 'budget', explicou_garantia: 'warranty', combinou_proximo_passo: 'next step' };
const OBJECOES = [
  { id: 'preco', rotulo: 'Price', icone: '💸', tom: 'medio', desc: 'says it is expensive, asks for a discount, or compares prices' },
  { id: 'confianca', rotulo: 'Trust', icone: '🤨', tom: 'medio', desc: 'is unsure about the caller, company, outcome, or installation' },
  { id: 'tempo', rotulo: 'Not now', icone: '⏳', tom: 'medio', desc: 'wants to think, asks for a later call, or says now is not a good time' },
  { id: 'decisor', rotulo: 'Another decision-maker', icone: '👥', tom: 'medio', desc: 'needs to talk with someone else first (spouse, business partner, family)' },
  { id: 'concorrente', rotulo: 'Competitor', icone: '🏷️', tom: 'medio', desc: 'already has a quote or proposal from another company' },
  { id: 'sem_interesse', rotulo: 'No interest', icone: '🚫', tom: 'ruim', desc: 'declines, wants to end the call, or asks not to be called again' },
  { id: 'nenhuma', rotulo: 'No objection', icone: '🙂', tom: 'bom', desc: 'no objection in this turn: the customer answers, asks a question, or agrees' },
];
const DICAS = {
  preco: '💡 Price objection: explain the installment plan and compare it with the current electricity bill.',
  confianca: '💡 Trust concern: give your name, company, and how you got their contact, then offer a free technical visit.',
  tempo: '💡 "I need to think": ask what information is missing and schedule a follow-up day and time.',
  decisor: '💡 Another decision-maker: invite them to join the technical visit.',
  concorrente: '💡 They have another quote: suggest comparing the warranty and panel output.',
  sem_interesse: '🛑 The customer asked to end the call: thank them and remove their number from the list.',
};

const ROTEIROS = [
  {
    titulo: 'Successful call',
    falas: [
      // i18n-exempt:start — Brazilian Portuguese dialogue is spoken-language evaluation data.
      { quem: 'vendedor', texto: 'Boa tarde, falo com a dona Márcia? Aqui é o Diego, da Solar Vivo, de energia solar. Antes de começar, aviso que esta ligação é gravada para a sua segurança, tudo bem?', esperado: { apresentou_empresa: true, avisou_gravacao: true, perguntou_necessidade: false, perguntou_orcamento: false, explicou_garantia: false, combinou_proximo_passo: false } },
      { quem: 'cliente', texto: 'Tudo bem, pode falar. Eu pedi o contato porque a conta de luz aqui em casa está passando de 600 reais.', esperado: { objecao: 'nenhuma', interesse: [2, 3] } },
      { quem: 'vendedor', texto: 'Entendi! Me conta: quantas pessoas moram aí e o telhado é de telha ou de laje? E a senhora pensa em pagar à vista ou parcelado, e mais ou menos quanto quer investir?', esperado: { apresentou_empresa: false, avisou_gravacao: false, perguntou_necessidade: true, perguntou_orcamento: true, explicou_garantia: false, combinou_proximo_passo: false } },
      { quem: 'cliente', texto: 'Somos em quatro, telhado de telha. Mas me disseram que isso custa uns 30 mil, aí fica caro pra mim.', esperado: { objecao: 'preco', interesse: [1, 2] } },
      { quem: 'vendedor', texto: 'Dá para parcelar em até 60 vezes, com parcela menor que a sua conta de luz de hoje. Os painéis têm garantia de 25 anos de geração, e a instalação, de 5 anos. Posso marcar uma visita técnica gratuita na quinta, às 10h?', esperado: { apresentou_empresa: false, avisou_gravacao: false, perguntou_necessidade: false, perguntou_orcamento: false, explicou_garantia: true, combinou_proximo_passo: true } },
      { quem: 'cliente', texto: 'Assim fica interessante. Quinta às 10 está ótimo, pode mandar o técnico.', esperado: { objecao: 'nenhuma', interesse: 3 } },
      // i18n-exempt:end
    ],
  },
  {
    titulo: 'Unsuccessful call',
    falas: [
      // i18n-exempt:start — Brazilian Portuguese dialogue is spoken-language evaluation data.
      { quem: 'vendedor', texto: 'Alô, seu Roberto? Tô ligando pra oferecer energia solar, tá numa promoção imperdível essa semana.', esperado: { apresentou_empresa: false, avisou_gravacao: false, perguntou_necessidade: false, perguntou_orcamento: false, explicou_garantia: false, combinou_proximo_passo: false } },
      { quem: 'cliente', texto: 'Quem tá falando? Como vocês conseguiram o meu número?', esperado: { objecao: 'confianca', interesse: [0, 1] } },
      { quem: 'vendedor', texto: 'A gente é parceiro de várias marcas. O kit completo sai por 28 mil, mas fechando hoje eu dou 10% de desconto.', esperado: { apresentou_empresa: false, avisou_gravacao: false, perguntou_necessidade: false, perguntou_orcamento: false, explicou_garantia: false, combinou_proximo_passo: false } },
      { quem: 'cliente', texto: '28 mil? Muito caro. E eu teria que ver isso com a minha esposa antes.', esperado: { objecao: ['preco', 'decisor'], interesse: [0, 1] } },
      { quem: 'vendedor', texto: 'Mas o desconto é só hoje, depois volta o preço normal. Fecha comigo agora que eu já mando o boleto.', esperado: { apresentou_empresa: false, avisou_gravacao: false, perguntou_necessidade: false, perguntou_orcamento: false, explicou_garantia: false, combinou_proximo_passo: false } },
      { quem: 'cliente', texto: 'Não, obrigado. Por favor, tira o meu número da lista.', esperado: { objecao: 'sem_interesse', interesse: 0 } },
      // i18n-exempt:end
    ],
  },
];
const ULTIMAS = new Set(ROTEIROS.map((r) => r.falas[r.falas.length - 1].texto));
const item = (id, rotulo, pergunta) => ({ id, tipo: 'noul', papel: 'checklist', quem: ['vendedor'], titulo: rotulo, tom: 'bom', rotuloSim: 'Done', rotuloNao: 'Not yet', pergunta });

export default {
  id: 'auditor-ligacoes',
  titulo: 'Call Auditor',
  emoji: '🎧',
  categoria: 'vendas',
  ordem: 32,
  resumo: 'At every turn of the call, Jev checks the salesperson against the script and reads the customer: objection, interest and what still needs doing.',
  descricao: 'For the salesperson, Jev checks six sales-script items; for the customer, it identifies objections and interest. Everything happens during the conversation: a tip follows each objection, and the call ends with a scorecard of what is still missing.',
  marcas: ['immediate', 'volume', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#0891b2', acento2: '#34d399' },

  contexto: {
    empresa: 'Solar Vivo — residential solar energy sold by phone',
    roteiro: 'the salesperson should: give their name and company; say the call is recorded; ask about the customer\'s needs and budget; explain the warranty; agree on a next step with a date and time',
  },

  decisoes: [
    item('apresentou_empresa', 'Introduced the company', 'In this turn, does the salesperson say both their own name and the company name?'),
    item('avisou_gravacao', 'Disclosed recording', 'In this turn, does the salesperson tell the customer the call is being recorded?'),
    item('perguntou_necessidade', 'Asked about needs', 'In this turn, does the salesperson ask about the customer\'s situation (the problem to solve, electricity bill, home, roof, or household size)?'),
    item('perguntou_orcamento', 'Asked about budget', 'In this turn, does the salesperson ask how much the customer wants or can invest, or how they prefer to pay (up front or in installments)? Stating a price without asking does not count.'),
    item('explicou_garantia', 'Explained the warranty', 'In this turn, does the salesperson explain the warranty (how long it lasts and what it covers)?'),
    item('combinou_proximo_passo', 'Agreed on a next step', 'In this turn, does the salesperson suggest or confirm a next step with a date or time (visit, proposal, follow-up call)? Pressuring the customer to close immediately does not count.'),
    {
      id: 'objecao', tipo: 'choice', papel: 'destaque', quem: ['cliente'], titulo: 'Customer objection', // i18n-exempt: stable speaker-routing value
      pergunta: 'What objection does the customer raise in this turn? If they only answer, ask a question, or agree, choose "No objection."',
      opcoes: OBJECOES,
    },
    {
      id: 'interesse', tipo: 'score', papel: 'medidor', quem: ['cliente'], titulo: 'Customer interest', // i18n-exempt: stable speaker-routing value
      pergunta: 'Based on this turn and the conversation so far, how interested is the customer in buying?',
      niveis: [
        { rotulo: 'None', desc: 'declines or wants to end the call' },
        { rotulo: 'Low', desc: 'listens, hesitates, or resists without commitment' },
        { rotulo: 'Interested', desc: 'shares information and explains the problem they want to solve' },
        { rotulo: 'Ready', desc: 'agrees to a visit, proposal, or next step' },
      ],
    },
  ],

  conversa: {
    skin: 'ligacao',
    titulo: 'Solar Vivo · Sales line',
    subtitulo: 'Recorded call · live review by Jev',
    avatar: '📞',
    participantes: {
      cliente: { nome: 'Customer', avatar: '🏠', lado: 'esq' },
      vendedor: { nome: 'Salesperson', avatar: '🎧', lado: 'dir' },
    },
    analisar: ['vendedor', 'cliente'], // i18n-exempt: stable conversation role identifiers
    voce: 'vendedor',
    escolherQuem: true,
    placeholder: 'Speak as the salesperson (e.g., "This is Ana from Solar Vivo…") or switch to the customer',
    tituloPlacar: 'Sales script · call scorecard',
    tituloAnalise: 'Jev reviewed each turn',
    ritmo: 1.5,
    // Badge on each turn: completed sales steps or the customer's objection.
    selo(resp, fala) {
      if (fala.quem === 'cliente') { // i18n-exempt: stable conversation role identifier
        const o = resp.objecao; const op = o && OBJECOES.find((x) => x.id === o.choice);
        return op && op.id !== 'nenhuma' ? { texto: `Objection: ${op.rotulo}`, icone: op.icone, tom: op.tom } : null;
      }
      const feitos = ITENS.filter((id) => resp[id] && resp[id].noul >= 0.5).map((id) => CURTO[id]);
      return feitos.length ? { texto: feitos.join(' · '), icone: '✓', tom: 'bom' } : { texto: 'No script items completed', icone: '⚠', tom: 'ruim' };
    },
    // System cards (our copy): a tip after an objection and the scorecard at the end.
    responder(resp, fala, ctx, estado) {
      estado.feitos = estado.feitos || {};
      for (const id of ITENS) if (resp[id] && resp[id].noul >= 0.5) estado.feitos[id] = true;
      const saida = [];
      const o = resp.objecao;
      if (o && DICAS[o.choice] && (o.probabilities[o.choice] || 0) >= 0.6) saida.push({ texto: DICAS[o.choice], quem: '__sistema', classe: 'sistema' });
      if (ULTIMAS.has(fala.texto)) {
        const n = ITENS.filter((id) => estado.feitos[id]).length;
        const falta = ITENS.filter((id) => !estado.feitos[id]).map((id) => CURTO[id]);
        saida.push({ texto: `📋 Call ended · script items completed: ${n} of ${ITENS.length}${falta.length ? ' · missing: ' + falta.join(', ') : ' ✅'}`, quem: '__sistema', classe: 'sistema' });
      }
      return saida.length ? saida : null;
    },
  },

  roteiros: ROTEIROS.map((r) => ({ ...r, falas: r.falas.map((f) => ({ ...f, depois: 1200 })) })),
};
