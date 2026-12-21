// An IVR That Understands — customers speak naturally, and Jev routes the call to the right department; angry customers go straight to a person.
// To adapt: replace the departments (desc is Jev's routing criterion; frase and confirma are spoken by the IVR) and the bank name.
const SETORES = [
  { id: 'segunda_via', rotulo: 'Billing copy', icone: '🧾', desc: 'wants another copy of a bill, invoice or account statement, or a payment code', frase: 'I understand: you need a copy of your bill. I will send it by text and email now, okay?', confirma: 'a copy of your bill' },
  { id: 'desbloqueio_cartao', rotulo: 'Unlock card', icone: '🔓', desc: 'the card is blocked, declined or not working at a terminal, and the person still has it', frase: 'I understand: you need to unlock your card. I will verify your details and unlock it next.', confirma: 'unlock your card' },
  { id: 'negociar_divida', rotulo: 'Debt negotiation', icone: '🤝', desc: 'an installment, bill or loan is overdue or due soon, and they want to split, defer, renegotiate or get a discount', frase: 'I understand: you want to discuss a debt. I have installment options for you. Transferring you now…', confirma: 'negotiate a debt' },
  { id: 'cancelar', rotulo: 'Cancellation', icone: '✂️', desc: 'wants to cancel a card, account, service or insurance policy', frase: 'I understand: you want to cancel. Before we continue, may I offer you 12 months with no annual fee?', confirma: 'cancel your card' },
  { id: 'perda_roubo', rotulo: 'Lost or stolen', icone: '🚨', desc: 'lost or had a card or phone stolen, or sees a purchase they did not make', frase: 'I understand: your card was lost or stolen. I have blocked it for your protection and will connect you with our security team.', confirma: 'report a lost or stolen card' },
  { id: 'falar_atendente', rotulo: 'Speak to an agent', icone: '🙋', desc: 'asks to speak to a person, agent or human, whatever the reason', frase: 'Sure, I will transfer you to an agent. The wait is under 2 minutes.', confirma: 'speak to an agent' },
  { id: 'encerrar', rotulo: 'End the call', icone: '👋', desc: 'thanks, says goodbye or says that is all', frase: 'Thank you for calling Banco Aurora. Have a great day!', confirma: 'end the call' },
  { id: 'nenhum', rotulo: 'Not understood', icone: '❔', desc: '"hello", a cut-off sentence, noise or a topic outside this list', frase: 'I am listening. In your own words, what can I help you with?', confirma: '' },
];
const LIMIAR_CONFIRMAR = 0.6;   // Below this confidence, the IVR confirms before routing.
const pct = (p) => Math.round((p || 0) * 100) + '%';

export default {
  id: 'ura-que-entende',
  titulo: 'An IVR That Understands',
  emoji: '☎️',
  categoria: 'voz',
  ordem: 61,
  resumo: 'The customer talks the way they talk ("my card will not go through at the store") and the call goes to the right department, no "press 1".',
  descricao: 'For each sentence, Jev chooses a department from a fixed list and detects frustration. With high confidence, the IVR routes the call; with low confidence, it confirms first. Frustrated customers go to a person without waiting in the queue. All IVR responses are prewritten.',
  marcas: ['immediate', 'closed list', 'confidence threshold'],
  motor: 'conversa',
  tema: { acento: '#6366f1', acento2: '#06b6d4' },

  contexto: {
    empresa: 'Banco Aurora, a fictional digital bank',
    canal: 'phone call; speech arrives as a transcript, one sentence at a time',
    regra: 'Frustrated customers go to a person without waiting. Requests to speak to a person do too.',
  },

  decisoes: [
    {
      id: 'setor', tipo: 'choice', papel: 'destaque', titulo: 'Department',
      pergunta: 'What does the customer want to resolve in the current sentence (use the call so far as context)? Choose by the PROBLEM they describe, even if they do not use the service name. If they ask for a person, choose "falar_atendente" even if they give a reason. Use "nenhum" for "hello", a cut-off sentence or a topic outside the list.',
      opcoes: SETORES.map(({ id, rotulo, icone, desc }) => ({ id, rotulo, icone, desc })),
    },
    {
      id: 'irritado', tipo: 'noul', papel: 'checklist', titulo: 'Frustration', rotulo: 'customer is frustrated', rotuloSim: 'frustrated', rotuloNao: 'calm', tom: 'ruim', alerta: true, limiar: 0.5,
      pergunta: 'Is the customer angry with the bank or its service: complaining, swearing, being sarcastic, saying they called several times or threatening to cancel or sue? Shock, urgency or worry (such as a stolen card) is NOT frustration.',
    },
  ],

  conversa: {
    skin: 'ligacao',
    titulo: 'Banco Aurora',
    subtitulo: 'Jev-powered IVR · no "press 1"',
    avatar: '🏦',
    abertura: '📞 Call in progress: Jev hears each customer sentence and chooses a department',
    participantes: {
      cliente: { nome: 'Customer', avatar: '🙂', lado: 'esq' },
      bot: { nome: 'Banco Aurora IVR', avatar: '🏦', lado: 'dir' },
    },
    analisar: ['cliente'],
    voce: 'cliente',
    placeholder: 'Speak as the customer (for example: "my bill did not arrive this month")',
    tituloPlacar: 'On the call now',
    selo(resp) {
      if (resp.irritado && resp.irritado.noul >= 0.5) return { texto: 'frustrated', tom: 'ruim', icone: '😠' };
      const op = SETORES.find((x) => x.id === (resp.setor && resp.setor.choice));
      return op && op.id !== 'nenhum' ? { texto: op.rotulo, tom: 'acento', icone: op.icone } : null;
    },
    responder(resp, fala, ctx, estado) {
      if (resp.irritado && resp.irritado.noul >= 0.5) {
        estado.humano = true;
        return { texto: 'I am sorry about your experience. I will connect you with an agent now, without a queue. 🙏', marca: 'frustrated → agent without a queue' };
      }
      const s = resp.setor;
      const op = SETORES.find((x) => x.id === (s && s.choice)) || SETORES[SETORES.length - 1];
      const conf = s && s.probabilities ? s.probabilities[s.choice] : 0;
      if (op.id === 'nenhum') return op.frase;
      if (conf < LIMIAR_CONFIRMAR) return { texto: `Just to confirm: you want to ${op.confirma}? You can say "yes" or explain again.`, marca: `confidence ${pct(conf)} → confirm first` };
      return { texto: op.frase, marca: `${op.icone} ${op.rotulo} · ${pct(conf)}` };
    },
  },

  roteiros: [
    {
      titulo: 'Card at the supermarket',
      falas: [
        { quem: 'bot', fixa: true, texto: 'Banco Aurora, boa tarde! Pode falar, do seu jeito, o que você precisa.' },
        { quem: 'cliente', texto: 'Oi, tô no caixa do mercado e meu cartão não passa de jeito nenhum. Diz que tá bloqueado.', esperado: { setor: 'desbloqueio_cartao', irritado: false } },
        { quem: 'cliente', texto: 'Ah, e aproveita e me manda a segunda via da fatura? Perdi o boleto.', esperado: { setor: 'segunda_via', irritado: false } },
        { quem: 'cliente', texto: 'Só isso, obrigada!', esperado: { setor: 'encerrar', irritado: false } },
      ],
    },
    {
      titulo: 'Stolen bag',
      falas: [
        { quem: 'bot', fixa: true, texto: 'Banco Aurora, boa noite! Pode falar, do seu jeito, o que você precisa.' },
        { quem: 'cliente', texto: 'Alô? Alô, tá me ouvindo?', esperado: { setor: 'nenhum', irritado: false } },
        { quem: 'cliente', texto: 'Levaram minha bolsa no ônibus agora há pouco. Carteira, cartão, tudo.', esperado: { setor: 'perda_roubo', irritado: false } },
        { quem: 'cliente', texto: 'E tem como adiar a parcela do empréstimo que vence amanhã? Fiquei sem nada.', esperado: { setor: 'negociar_divida', irritado: false } },
      ],
    },
    {
      titulo: 'Angry customer',
      falas: [
        { quem: 'bot', fixa: true, texto: 'Banco Aurora, boa tarde! Pode falar, do seu jeito, o que você precisa.' },
        { quem: 'cliente', texto: 'Boa tarde. Eu queria cancelar o meu cartão de crédito, por favor.', esperado: { setor: 'cancelar', irritado: false } },
        { quem: 'cliente', texto: 'Não quero oferta nenhuma! É a terceira vez que eu ligo pra isso. Me passa pra uma pessoa!', esperado: { setor: 'falar_atendente', irritado: true } },
      ],
    },
  ],
};
