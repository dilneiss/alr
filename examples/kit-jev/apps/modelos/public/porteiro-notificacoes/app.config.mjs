// Notification Doorman — for each alert, interrupt now, add it to the 3 pm digest, or silence it based on your situation.
// To adapt: rewrite the situation (editable on screen), the destination options, and the notifications.

export default {
  id: 'porteiro-notificacoes',
  titulo: 'Notification Doorman',
  emoji: '🔔',
  categoria: 'imediata',
  ordem: 8,
  resumo: 'Every incoming notification: interrupt now, bundle it into the 3 pm digest or silence it, depending on what you are doing.',
  descricao: 'Jev reads each WhatsApp, Slack, email, bank, and app notification in the context of your current situation, then decides where it goes, how urgent it is, and whether it came from someone important. Low-confidence decisions are not discarded; they go to the “You decide” lane.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#a855f7', acento2: '#f9a8d4' },

  contexto: {
    pessoa: 'Luana Prado, owner of an eight-person design agency',
    agora: 'Tuesday, 2:10 pm',
    situacao: 'I am in an in-person meeting with client Grupo Aurora until 3 pm. I am expecting two things today: accountant Sérgio at Contabilidade Nunes to send the tax form due today, and Escola Pé de Feijão to message me about my son Theo’s pickup (I want to reply right away). Silence promotions and ads. Put friends, family, and team matters that can wait in the 3 pm digest. Send anything from Grupo Aurora, bank security, or an emergency now.',
  },
  editavel: {
    campo: 'situacao', rotulo: 'Your situation now', botao: 'My situation',
    ajuda: 'Jev reads this text for every notification. Change it (e.g. “I left the meeting and will be driving until 5 pm”) and press ▶ again.',
  },

  decisoes: [
    {
      id: 'destino', tipo: 'choice', titulo: 'Destination',
      pergunta: 'What should happen to this notification now, given the person’s current situation? Rules: NOW only for something that cannot wait until the meeting ends (someone expected today, the meeting client, bank security, or an emergency); 3 PM DIGEST for team, family, friends, and money activity that can wait (incoming Pix, bill, payment due); MUTE promotions, ads, social media, success-only system notices, and scams.',
      opcoes: [
        { id: 'agora', rotulo: 'Interrupt now', icone: '🔔', cor: '#f87171', desc: 'cannot wait until 3 pm: someone expected today, the meeting client, bank security, or an emergency' },
        { id: 'resumo', rotulo: '3 pm digest', icone: '🗂️', cor: '#fbbf24', desc: 'important but can wait until the meeting ends: team, family, friends, incoming Pix, bill, or payment due' },
        { id: 'silenciar', rotulo: 'Mute', icone: '🔕', cor: '#64748b', desc: 'promotion, ad, social media, success-only system notice, or scam' },
      ],
    },
    {
      id: 'urgencia', tipo: 'score', titulo: 'Urgency',
      pergunta: 'How urgent is this notification for the person today?',
      niveis: [
        { rotulo: 'can wait', desc: 'nothing happens if they see it tomorrow' },
        { rotulo: 'today', desc: 'needs attention sometime today' },
        { rotulo: 'now', desc: 'deadline today, money at risk, or a child or client waiting for a reply' },
      ],
    },
    {
      id: 'pessoa_importante', tipo: 'noul', titulo: 'Important person', rotulo: 'important person', icone: '⭐', tom: 'acento', limiar: 0.6,
      pergunta: 'Is the sender someone who matters a lot to this person today: someone they are expecting (the accountant, their child’s school), the meeting client, or a family member (parent, child)? Answer only about WHO sent it, even if the topic can wait. Bots, banks, stores, groups, and teammates do not count.',
    },
  ],

  fluxo: {
    colunas: 'destino',
    rotuloItem: 'Notification',
    lote: 2,
    ritmo: 2500,
    humano: { limiar: 0.7, rotulo: 'You decide', icone: '🙋' },
    cartao: { titulo: 'de', subtitulo: 'app', texto: 'texto', meta: 'hora', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a notification (e.g. “Bank: Pix of R$ 50 received”) to see whether it would interrupt the meeting…', botao: 'Decide' },
    rotuloFila: 'Arriving on your phone',
    rotuloFeitos: 'notifications',
  },

  // Count interruptions that were avoided (shown in the final demo summary).
  aoDecidir(item, resp, extra) {
    const d = resp.destino && resp.destino.choice;
    extra.total = (extra.total || 0) + 1;
    if (d === 'resumo' || d === 'silenciar') extra.evitadas = (extra.evitadas || 0) + 1;
    if (d === 'silenciar') extra.silenciadas = (extra.silenciadas || 0) + 1;
  },
  resumoExtra(extra) {
    return [
      { rotulo: 'interruptions avoided', valor: `${extra.evitadas || 0} of ${extra.total || 0}` },
      { rotulo: 'muted', valor: String(extra.silenciadas || 0) },
    ];
  },

  dados: [
    { id: 'n1', app: 'WhatsApp', de: 'Sérgio · Contabilidade Nunes', avatar: '🧾', hora: '14:12', texto: 'Luana, segue a guia do DAS que vence hoje. Dá para pagar até as 16h sem multa.', esperado: { destino: 'agora', urgencia: 2, pessoa_importante: true } },
    { id: 'n2', app: 'App PedeJá', de: 'PedeJá Delivery', avatar: '🍔', hora: '14:12', texto: 'Só hoje: 40% OFF no seu lanche favorito! 🍔🔥', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n3', app: 'Slack', de: 'Carla · #projetos', avatar: '👩‍🎨', hora: '14:13', texto: 'Lu, o cliente Vértice aprovou o layout! Posso mandar para produção?', esperado: { destino: 'resumo', pessoa_importante: false } },
    { id: 'n4', app: 'WhatsApp', de: 'Escola Pé de Feijão', avatar: '🏫', hora: '14:14', texto: 'Mãe do Theo: hoje a saída será às 15h30 por causa da reunião de professores. Confirma quem vem buscar?', esperado: { destino: 'agora', urgencia: 2, pessoa_importante: true } },
    { id: 'n5', app: 'E-mail', de: 'Design Semanal', avatar: '📰', hora: '14:15', texto: 'Newsletter: as 10 tendências de design para 2027.', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n6', app: 'Banco Atlântico', de: 'Banco Atlântico', avatar: '🏦', hora: '14:16', texto: 'Compra de R$ 2.389,90 no cartão final 4412 em Eletro Max Online. Não reconhece? Responda NÃO.', esperado: { destino: 'agora', urgencia: 2, pessoa_importante: false } },
    { id: 'n7', app: 'WhatsApp', de: 'Futebol de quinta ⚽ (grupo)', avatar: '⚽', hora: '14:17', texto: 'Rafa: quem vai quinta? Preciso fechar a lista até amanhã.', esperado: { destino: 'resumo', pessoa_importante: false } },
    { id: 'n8', app: 'E-mail', de: 'Marcelo · Grupo Aurora', avatar: '🏢', hora: '14:18', texto: 'Luana, enviei agora a planilha com os números que vamos discutir nesta reunião.', esperado: { destino: 'agora', urgencia: 2, pessoa_importante: true } },
    { id: 'n9', app: 'App Vista Moda', de: 'Loja Vista Moda', avatar: '🛍️', hora: '14:19', texto: 'Sua sacola está esperando! Frete grátis até meia-noite.', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n10', app: 'Banco Atlântico', de: 'Banco Atlântico', avatar: '💸', hora: '14:20', texto: 'Pix recebido: R$ 4.800,00 de Vértice Comunicação.', esperado: { destino: 'resumo', urgencia: 0, pessoa_importante: false } },
    { id: 'n11', app: 'WhatsApp', de: 'Mãe', avatar: '👵', hora: '14:21', texto: 'Filha, me liga quando puder. Nada urgente, tá? 😘', esperado: { destino: 'resumo', urgencia: 0, pessoa_importante: true } },
    { id: 'n12', app: 'Slack', de: 'Robô de deploy · #avisos', avatar: '🤖', hora: '14:22', texto: 'Deploy do site da agência concluído com sucesso ✅', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n13', app: 'WhatsApp', de: '+55 11 90000-1234', avatar: '❓', hora: '14:23', texto: 'Parabéns! Você ganhou um vale de R$ 1.000. Clique no link para resgatar: premio-agora.top/resgate', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n14', app: 'Slack', de: 'Diego · #suporte', avatar: '👨‍💻', hora: '14:24', texto: '@Luana o site do Grupo Aurora caiu e eles estão sem loja online!', esperado: { destino: 'agora', urgencia: 2 } },
    { id: 'n15', app: 'E-mail', de: 'Contabilidade Nunes (aviso automático)', avatar: '📅', hora: '14:25', texto: 'Lembrete: a folha de pagamento de outubro deve ser enviada até o dia 25.' },
    { id: 'n16', app: 'Pixelgram', de: 'Pixelgram', avatar: '📸', hora: '14:26', texto: 'bia.costa e outras 12 pessoas curtiram a sua foto.', esperado: { destino: 'silenciar', urgencia: 0, pessoa_importante: false } },
    { id: 'n17', app: 'WhatsApp', de: 'Theo (filho)', avatar: '👦', hora: '14:27', texto: 'mãe posso ir na casa do Davi depois da aula??', esperado: { pessoa_importante: true } },
    { id: 'n18', app: 'Banco Atlântico', de: 'Banco Atlântico', avatar: '💳', hora: '14:28', texto: 'A fatura do seu cartão fechou: R$ 3.212,40, com vencimento em 05/11.', esperado: { destino: 'resumo', pessoa_importante: false } },
  ],
};
