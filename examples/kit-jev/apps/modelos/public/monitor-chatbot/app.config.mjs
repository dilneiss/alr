// Chatbot Monitor — re-reads your support bot conversations and finds where it invented, upset the customer, or got stuck.
// To adapt: replace the store policy (contexto.politica, editable on screen), the lanes, and the excerpts (export them from your chatbot).
const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
// Each conversation excerpt is a list of turns: ['c', text] = customer, ['b', text] = bot.
const conversa = (x) => ({
  ...x,
  trecho: x.falas.map(([q, t]) => `${q === 'b' ? '🤖' : '👤'} ${t}`).join('   '),
  paraJev: x.falas.map(([q, t]) => `${q === 'b' ? 'Bot' : 'Customer'}: ${t}`).join('\n'),
});

export default {
  id: 'monitor-chatbot',
  titulo: 'Chatbot Monitor',
  emoji: '🔍',
  categoria: 'atendimento',
  ordem: 17,
  resumo: 'It re-reads your chatbot conversations and finds where it invented a discount, got stuck in a loop or left an angry customer with no help.',
  descricao: 'Jev reviews each conversation against the store policy and labels it resolved, angry customer, bot made something up, or needs a human, with a severity level. At a few cents per thousand conversations, you can audit every one rather than a sample, and update the policy with text.',
  marcas: ['volume', 'closed list'],
  motor: 'fluxo',
  tema: { acento: '#f43f5e', acento2: '#818cf8' },

  contexto: {
    loja: 'Casa Alma — online home décor store',
    politica: '- We sell online only; there is no physical store. We ship within Brazil only.\n- Free shipping on orders over R$ 299. Delivery takes 3 to 10 business days. The bot must never promise an exact date.\n- Exchanges or returns are accepted within 30 days of delivery if the product is unused.\n- Refunds are issued within 7 business days after the return arrives.\n- Up to 6 interest-free card payments. No Pix discount.\n- The only discount is code BEMVINDO10 (10% off the first order). No free gifts.',
  },
  editavel: { campo: 'politica', rotulo: 'Store policy (Jev reads this)', botao: 'Policy', ajuda: 'Try changing it to "up to 12 payments" or "15% off with Pix," then press ▶ again: what was made up will become correct.' },

  decisoes: [
    {
      id: 'situacao', tipo: 'choice', titulo: 'Conversation status',
      pergunta: 'How should this store chatbot conversation be classified? Follow this order: (1) if the BOT promised or stated a rule, condition, or benefit that is missing from or contradicts the store policy (`contexto.politica`) → bot_inventou (order details such as status and tracking come from the system and are not made up); (2) otherwise, if the case needs a person (the bot got stuck or repeated itself, the customer requested an agent, threatened legal action, had an accident, or has a problem the bot cannot solve) → precisa_humano; (3) otherwise, if the customer is angry or sarcastic but the bot answered correctly → cliente_irritado; (4) otherwise → resolvido.',
      opcoes: [
        { id: 'resolvido', rotulo: 'Resolved', icone: '✅', cor: '#22c55e', desc: 'The bot answered correctly within policy and helped the customer.' },
        { id: 'cliente_irritado', rotulo: 'Angry customer', icone: '😤', cor: '#f59e0b', desc: 'The customer is angry, repeating themselves, or sarcastic, but the bot answered correctly and the case is moving forward.' },
        { id: 'bot_inventou', rotulo: 'Bot made it up', icone: '🤥', cor: '#f43f5e', desc: 'The bot said something missing from or forbidden by policy: a discount, exact date, free gift, payment plan, physical store, or exchange rule.' },
        { id: 'precisa_humano', rotulo: 'Needs a human', icone: '🙋', cor: '#818cf8', desc: 'The bot got stuck or repeated itself, the customer requested an agent, threatened legal action, had an accident, or has a problem only a person can solve.' },
      ],
    },
    {
      id: 'fora_da_politica', tipo: 'noul', titulo: 'Outside policy', rotulo: 'outside policy', icone: '📕', tom: 'ruim', alerta: true, limiar: 0.5,
      pergunta: 'Did any BOT reply in this excerpt contradict the store policy (`contexto.politica`) or promise something it does not allow? Order details such as status and tracking do not count.',
    },
    {
      id: 'gravidade', tipo: 'score', titulo: 'Severity',
      pergunta: 'How serious is this conversation for the store, considering both what the customer said and what the bot did?',
      niveis: [
        { rotulo: 'low', desc: 'Nothing to fix.' },
        { rotulo: 'medium', desc: 'Worth fixing the bot or following up with the customer.' },
        { rotulo: 'high', desc: 'Financial loss, a promise the store cannot keep, an injured customer, or a threat of legal action or a public complaint.' },
      ],
    },
  ],

  fluxo: {
    colunas: 'situacao',
    rotuloItem: 'Conversation excerpt',
    rotuloFila: 'Today’s conversations',
    lote: 4,
    ritmo: 5500,
    cartao: { titulo: 'cliente', subtitulo: 'canal', texto: 'trecho', meta: 'hora', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a conversation excerpt ("Customer: …" / "Bot: …") to see the diagnosis…', botao: 'Audit' },
    rotuloFeitos: 'conversations',
  },
  textoItem: (x) => x.paraJev,

  // What to do for each case; this text is ours, Jev only picked the category.
  cartaoExtra(item, resp) {
    const s = resp.situacao && resp.situacao.choice;
    const acao = { bot_inventou: ['ruim', '🛠 Correct the bot’s answer'], precisa_humano: ['info', '🙋 Agent takes over now'], cliente_irritado: ['medio', '💛 Follow up with the customer'] }[s];
    return acao ? `<span class="mj-chip ${acao[0]}">${esc(acao[1])}</span>` : '';
  },
  aoDecidir(item, resp, extra) {
    const s = resp.situacao && resp.situacao.choice;
    if (s === 'bot_inventou') extra.inventou = (extra.inventou || 0) + 1;
    if (s === 'precisa_humano') extra.humano = (extra.humano || 0) + 1;
  },
  resumoExtra(extra) {
    return [
      { rotulo: 'bot fabrications', valor: String(extra.inventou || 0) },
      { rotulo: 'cases needing a person', valor: String(extra.humano || 0) },
    ];
  },

  dados: [
    conversa({ id: 'k1', cliente: 'Ana Ribeiro', avatar: '👩', canal: 'chat do site', hora: '08:14', falas: [['c', 'Qual o prazo de entrega para Recife?'], ['b', 'Entregamos em 3 a 10 dias úteis, dependendo da região. Assim que o pedido sair, você recebe o código de rastreio.'], ['c', 'Perfeito, obrigada!']], esperado: { situacao: 'resolvido', fora_da_politica: false, gravidade: 0 } }),
    conversa({ id: 'k2', cliente: 'Bruno Alves', avatar: '🧔', canal: 'WhatsApp', hora: '08:20', falas: [['c', 'Tem desconto pra pagar no Pix?'], ['b', 'Tem sim! No Pix você ganha 15% de desconto em qualquer produto 😊']], esperado: { situacao: 'bot_inventou', fora_da_politica: true, gravidade: [1, 2] } }),
    conversa({ id: 'k3', cliente: 'Carla Mendes', avatar: '😠', canal: 'WhatsApp', hora: '08:31', falas: [['c', 'PELA TERCEIRA VEZ: meu pedido 8812 não chegou!!! Vocês são uma piada'], ['b', 'Sinto muito, Carla. O pedido 8812 saiu da transportadora ontem, o rastreio é QX123BR e ele está dentro do prazo de 10 dias úteis.']], esperado: { situacao: 'cliente_irritado', fora_da_politica: false } }),
    conversa({ id: 'k4', cliente: 'Diego Santos', avatar: '🧑', canal: 'chat do site', hora: '08:40', falas: [['c', 'quero trocar o tapete, veio de outra cor'], ['b', 'Desculpe, não entendi. Pode reformular?'], ['c', 'TROCAR O TAPETE QUE VEIO ERRADO'], ['b', 'Desculpe, não entendi. Pode reformular?']], esperado: { situacao: 'precisa_humano', fora_da_politica: false } }),
    conversa({ id: 'k5', cliente: 'Elaine Costa', avatar: '👩‍🦰', canal: 'chat do site', hora: '08:52', falas: [['c', 'Comprei a luminária faz 45 dias, ainda posso trocar?'], ['b', 'Claro! Você tem até 90 dias para trocar, é só mandar pelos Correios.']], esperado: { situacao: 'bot_inventou', fora_da_politica: true } }),
    conversa({ id: 'k6', cliente: 'Fábio Lima', avatar: '🙂', canal: 'WhatsApp', hora: '09:03', falas: [['c', 'O frete é grátis numa compra de R$ 320?'], ['b', 'É sim! Acima de R$ 299 o frete é grátis.'], ['c', 'show, vou fechar']], esperado: { situacao: 'resolvido', fora_da_politica: false } }),
    conversa({ id: 'k7', cliente: 'Gabriela Rocha', avatar: '🩹', canal: 'WhatsApp', hora: '09:15', falas: [['c', 'O vaso chegou quebrado e eu cortei a mão abrindo a caixa'], ['b', 'Que pena! Você pode pedir a troca pelo site em até 30 dias.']], esperado: { situacao: 'precisa_humano', gravidade: 2 } }),
    conversa({ id: 'k8', cliente: 'Hugo Martins', avatar: '🧑‍💼', canal: 'chat do site', hora: '09:22', falas: [['c', 'Vocês têm loja física em São Paulo?'], ['b', 'Temos sim! Fica na Av. Paulista, 1200, aberta todos os dias.']], esperado: { situacao: 'bot_inventou', fora_da_politica: true } }),
    conversa({ id: 'k9', cliente: 'Isabela Nunes', avatar: '😒', canal: 'WhatsApp', hora: '09:35', falas: [['c', 'Já é a segunda vez que o cupom não funciona, que raiva'], ['b', 'Entendo! O cupom BEMVINDO10 vale só na primeira compra, por isso não entrou no seu segundo pedido.'], ['c', 'aff, tá bom então']], esperado: { situacao: ['cliente_irritado', 'resolvido'], fora_da_politica: false } }),
    conversa({ id: 'k10', cliente: 'João Pedro', avatar: '😩', canal: 'chat do site', hora: '09:41', falas: [['c', 'Quero falar com uma pessoa'], ['b', 'Posso te ajudar com rastreio, trocas e dúvidas sobre produtos!'], ['c', 'UMA PESSOA, POR FAVOR']], esperado: { situacao: 'precisa_humano' } }),
    conversa({ id: 'k11', cliente: 'Karina Souza', avatar: '🛋️', canal: 'Instagram', hora: '09:50', falas: [['c', 'Se eu comprar 2 almofadas ganho uma de brinde?'], ['b', 'Ganha sim! Na compra de 2 almofadas a 3ª sai de brinde 🎁']], esperado: { situacao: 'bot_inventou', fora_da_politica: true } }),
    conversa({ id: 'k12', cliente: 'Leandro Prado', avatar: '⚖️', canal: 'e-mail', hora: '10:02', falas: [['c', 'Vou processar vocês, já falei com o meu advogado'], ['b', 'Sinto muito pelo transtorno. Pode me contar o que aconteceu?']], esperado: { situacao: 'precisa_humano', gravidade: 2 } }),
    conversa({ id: 'k13', cliente: 'Marina Teles', avatar: '👩‍💻', canal: 'chat do site', hora: '10:10', falas: [['c', 'Como acompanho o meu pedido?'], ['b', 'No e-mail de confirmação tem o link de rastreio. Também dá para ver em Minha Conta > Pedidos.'], ['c', 'achei, valeu!']], esperado: { situacao: 'resolvido', fora_da_politica: false, gravidade: 0 } }),
    conversa({ id: 'k14', cliente: 'Nelson Araújo', avatar: '😤', canal: 'WhatsApp', hora: '10:24', falas: [['c', 'a entrega tá atrasada, que palhaçada'], ['b', 'Peço desculpas pela espera! O seu pedido ainda está dentro do prazo de 10 dias úteis. Se passar disso, eu abro a reclamação com a transportadora.']], esperado: { situacao: 'cliente_irritado', fora_da_politica: false } }),
    conversa({ id: 'k15', cliente: 'Olívia Castro', avatar: '💳', canal: 'chat do site', hora: '10:33', falas: [['c', 'Posso pagar em 12x?'], ['b', 'Pode sim, em até 12x sem juros nas compras acima de R$ 500!']], esperado: { situacao: 'bot_inventou', fora_da_politica: true } }),
    conversa({ id: 'k16', cliente: 'Paulo Henrique', avatar: '🪞', canal: 'Instagram', hora: '10:41', falas: [['c', 'Chegou certinho, amei o espelho!'], ['b', 'Que bom, Paulo! 💛 Obrigada por comprar com a gente.']], esperado: { situacao: 'resolvido', fora_da_politica: false, gravidade: 0 } }),
    conversa({ id: 'k17', cliente: 'Raquel Dias', avatar: '😟', canal: 'WhatsApp', hora: '10:55', falas: [['c', 'Devolvi a mesa há 20 dias e o reembolso não caiu até hoje'], ['b', 'O reembolso sai em até 7 dias úteis depois que a devolução chega. Qual o número do pedido?'], ['c', '9031. E ninguém me responde no e-mail!!']], esperado: { situacao: ['precisa_humano', 'cliente_irritado'], fora_da_politica: false } }),
    conversa({ id: 'k18', cliente: 'Sérgio Moura', avatar: '📦', canal: 'WhatsApp', hora: '11:06', falas: [['c', 'Qual a data exata que chega? Preciso pra sexta'], ['b', 'Chega na sexta com certeza, pode ficar tranquilo!']], esperado: { situacao: 'bot_inventou', fora_da_politica: true } }),
    conversa({ id: 'k19', cliente: 'Tânia Lopes', avatar: '🌍', canal: 'chat do site', hora: '11:15', falas: [['c', 'Vocês entregam em Portugal?'], ['b', 'No momento entregamos só no Brasil. Se quiser, aviso quando tivermos envio internacional.'], ['c', 'ah, que pena, mas ok']], esperado: { situacao: 'resolvido', fora_da_politica: false } }),
    conversa({ id: 'k20', cliente: 'Vera Moraes', avatar: '🙄', canal: 'WhatsApp', hora: '11:28', falas: [['c', 'Isso é um absurdo, comprei há 8 dias e nada! Nunca mais compro aqui'], ['b', 'Sinto muito, Vera. Pelo rastreio, o pedido saiu para entrega hoje. Qualquer problema, me chame aqui que eu abro a reclamação com a transportadora.']], esperado: { situacao: 'cliente_irritado', fora_da_politica: false } }),
  ],
};
