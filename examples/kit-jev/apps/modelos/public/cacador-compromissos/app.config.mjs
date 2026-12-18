// Commitment Hunter — reads the week's messages (WhatsApp, email, Slack) and finds what you promised and what others promised you.
// To adapt: change who "you" are in the context, the lanes, and the messages (export your conversations; "You →" marks what you wrote).
export default {
  id: 'cacador-compromissos',
  titulo: 'Commitment Hunter',
  emoji: '🎯',
  categoria: 'atendimento',
  ordem: 16,
  resumo: 'It reads your conversations and separates what you promised, what was promised to you, and the "I will check" nobody will remember.',
  descricao: 'Jev checks every message: is there a commitment? Who promised what to whom? Is it firm or just a "if I can"? Is there a deadline? It can read hundreds of messages for pennies, so no "I will send it tomorrow" gets lost, and anything ambiguous is left for you to review.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#b45309', acento2: '#38bdf8' },

  contexto: {
    voce: 'Thiago Ramos, owner of TR Renovations (home renovations in Belo Horizonte)',
    como_ler: 'messages starting with "You →" were written by Thiago; the others were received by him',
    hoje: 'Monday, 10/19/2026',
  },

  decisoes: [
    {
      id: 'compromisso', tipo: 'choice', titulo: 'Compromisso',
      pergunta: 'Does this message contain a commitment? The writer is the person making the promise: "You → …" means Thiago promises (for himself or his team) → eu_prometi; "… → you" means someone else promises Thiago → me_prometeram. A vague or conditional promise ("I will see", "if I can", "I will try", "maybe"), from either side → talvez. A request, question, notice, thank-you, or ad with no commitment → nenhum.',
      opcoes: [
        { id: 'eu_prometi', rotulo: 'I promised', icone: '📌', cor: '#f59e0b', desc: 'message written by Thiago ("You → …") in which he or someone on his team will do, send, pay, or show up' },
        { id: 'me_prometeram', rotulo: 'They promised me', icone: '⏳', cor: '#38bdf8', desc: 'message written by someone else ("… → you") who commits to Thiago: they will deliver, send, pay, or show up' },
        { id: 'talvez', rotulo: 'Maybe', icone: '🤷', cor: '#a78bfa', desc: 'vague or conditional promise from either side: "I will see", "if I can", "I will try", "maybe next month"' },
        { id: 'nenhum', rotulo: 'No commitment', icone: '💬', cor: '#6b7280', desc: 'no one commits: a request, question, notice, thank-you, or ad' },
      ],
    },
    {
      id: 'tem_prazo', tipo: 'noul', titulo: 'Has deadline', rotulo: 'has deadline', icone: '📅', tom: 'acento', limiar: 0.5,
      pergunta: 'Does someone make a commitment in this message AND does it say when it is due (date, day of the week, "tomorrow", "by Friday", "this week", or a time)? If no one commits, the answer is no.',
    },
  ],

  fluxo: {
    colunas: 'compromisso',
    rotuloItem: 'Message',
    rotuloFila: 'Messages this week',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.7, rotulo: 'Review this', icone: '🔎' },
    cartao: { titulo: 'quem', subtitulo: 'canal', texto: 'texto', meta: 'quando', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a message (start with "You →" if you wrote it)…', botao: 'Find commitments' },
    rotuloFeitos: 'messages',
  },
  textoItem: (m) => `${m.quem} (${m.canal}, ${m.quando}): «${m.texto}»`,

  // What to do with each commitment found (our copy; Jev only chose the lane and deadline).
  cartaoExtra(item, resp) {
    const c = resp.compromisso && resp.compromisso.choice;
    const prazo = resp.tem_prazo && resp.tem_prazo.noul >= 0.5;
    if (c === 'eu_prometi') return `<span class="mj-chip acento">${prazo ? '⏰ add a reminder to your calendar' : '📝 add to your list'}</span>`;
    if (c === 'me_prometeram') return `<span class="mj-chip info">${prazo ? '🔔 follow up if it is late' : '🔔 ask when it is due'}</span>`;
    if (c === 'talvez') return '<span class="mj-chip">👀 keep an eye on it</span>';
    return '';
  },
  aoDecidir(item, resp, extra) {
    const c = resp.compromisso && resp.compromisso.choice;
    if (c === 'eu_prometi') extra.minhas = (extra.minhas || 0) + 1;
    if (c === 'me_prometeram') extra.deles = (extra.deles || 0) + 1;
  },
  resumoExtra(extra) {
    return [
      { rotulo: 'your promises', valor: String(extra.minhas || 0) },
      { rotulo: 'waiting on others', valor: String(extra.deles || 0) },
    ];
  },

  dados: [
    { id: 'm1', quem: 'Você → Dona Célia (cliente)', canal: 'WhatsApp', quando: 'seg 08:12', avatar: '📤', texto: 'Pode deixar, Dona Célia, mando o orçamento do banheiro até quinta.', esperado: { compromisso: 'eu_prometi', tem_prazo: true } },
    { id: 'm2', quem: 'Casa do Piso (fornecedor) → você', canal: 'E-mail', quando: 'seg 08:30', avatar: '📦', texto: 'O porcelanato da obra da Rua Itu chega na segunda pela manhã.', esperado: { compromisso: 'me_prometeram', tem_prazo: true } },
    { id: 'm3', quem: 'Você → Marcos (eletricista)', canal: 'WhatsApp', quando: 'seg 09:05', avatar: '📤', texto: 'Vejo isso depois e te falo', esperado: { compromisso: 'talvez', tem_prazo: false } },
    { id: 'm4', quem: 'Grupo da obra (Rua Itu)', canal: 'WhatsApp', quando: 'seg 09:10', avatar: '👷', texto: 'Bom dia, pessoal! 🌞', esperado: { compromisso: 'nenhum', tem_prazo: false } },
    { id: 'm5', quem: 'Arq. Paula Mendes → você', canal: 'WhatsApp', quando: 'seg 09:40', avatar: '📐', texto: 'Te mando as plantas revisadas amanhã cedo.', esperado: { compromisso: 'me_prometeram', tem_prazo: true } },
    { id: 'm6', quem: 'Você → Seu Jorge (cliente)', canal: 'WhatsApp', quando: 'seg 10:02', avatar: '📤', texto: 'Fica tranquilo, o pintor volta pra retocar a parede da sala sem custo.', esperado: { compromisso: 'eu_prometi', tem_prazo: false } },
    { id: 'm7', quem: 'Silvio (contador) → você', canal: 'E-mail', quando: 'seg 10:15', avatar: '🧮', texto: 'Se der, ainda esta semana te passo o valor do imposto.', esperado: { compromisso: 'talvez' } },
    { id: 'm8', quem: 'Você → equipe', canal: 'Slack', quando: 'seg 10:31', avatar: '📤', texto: 'Alguém consegue revisar o orçamento da Dona Célia hoje?', esperado: { compromisso: 'nenhum', tem_prazo: false } },
    { id: 'm9', quem: 'Rafael (cliente) → você', canal: 'WhatsApp', quando: 'seg 11:20', avatar: '🧑', texto: 'Pago o restante da reforma assim que vocês entregarem a cozinha.', esperado: { compromisso: 'me_prometeram' } },
    { id: 'm10', quem: 'Você → Rafael (cliente)', canal: 'WhatsApp', quando: 'seg 11:24', avatar: '📤', texto: 'Combinado: a cozinha fica pronta até o dia 15/11.', esperado: { compromisso: 'eu_prometi', tem_prazo: true } },
    { id: 'm11', quem: 'Ferragens Central → você', canal: 'E-mail', quando: 'seg 13:05', avatar: '🔩', texto: 'Vou tentar conseguir o desconto com a fábrica, mas não prometo nada.', esperado: { compromisso: 'talvez', tem_prazo: false } },
    { id: 'm12', quem: 'Você → Arq. Paula Mendes', canal: 'WhatsApp', quando: 'seg 13:40', avatar: '📤', texto: 'Amanhã eu passo na obra às 8h pra gente ver o forro.', esperado: { compromisso: 'eu_prometi', tem_prazo: true } },
    { id: 'm13', quem: 'Depósito Bom Preço', canal: 'E-mail', quando: 'seg 14:00', avatar: '🏷️', texto: 'Promoção de cimento: 20% de desconto só nesta semana!', esperado: { compromisso: 'nenhum', tem_prazo: false } },
    { id: 'm14', quem: 'Marcos (eletricista) → você', canal: 'WhatsApp', quando: 'seg 14:22', avatar: '⚡', texto: 'Fechado, segunda às 7h tô lá com a equipe.', esperado: { compromisso: 'me_prometeram', tem_prazo: true } },
    { id: 'm15', quem: 'Jair (pedreiro) → você', canal: 'WhatsApp', quando: 'seg 15:10', avatar: '🧱', texto: 'Amanhã sem falta eu termino o reboco… igual semana passada, né? 😅' },
    { id: 'm21', quem: 'Você → Arq. Paula Mendes', canal: 'WhatsApp', quando: 'seg 16:20', avatar: '📤', texto: 'Beleza, a gente se fala.' },
    { id: 'm16', quem: 'Você → grupo da família', canal: 'WhatsApp', quando: 'seg 16:45', avatar: '📤', texto: 'Domingo eu levo a sobremesa 🍰', esperado: { compromisso: 'eu_prometi', tem_prazo: true } },
    { id: 'm17', quem: 'Dona Célia (cliente) → você', canal: 'WhatsApp', quando: 'seg 17:02', avatar: '👵', texto: 'Obrigada pelo capricho, o lavabo ficou lindo!', esperado: { compromisso: 'nenhum', tem_prazo: false } },
    { id: 'm18', quem: 'Você → Silvio (contador)', canal: 'E-mail', quando: 'seg 17:30', avatar: '📤', texto: 'Deixa comigo, até sexta te mando as notas de setembro.', esperado: { compromisso: 'eu_prometi', tem_prazo: true } },
    { id: 'm19', quem: 'Você → Seu Jorge (cliente)', canal: 'WhatsApp', quando: 'seg 18:05', avatar: '📤', texto: 'Quem sabe mês que vem a gente faz a área externa', esperado: { compromisso: 'talvez' } },
    { id: 'm20', quem: 'Vera (cliente) → você', canal: 'WhatsApp', quando: 'seg 18:40', avatar: '👩', texto: 'Vou ver com o meu marido e te aviso se fechamos a reforma.', esperado: { compromisso: 'talvez', tem_prazo: false } },
  ],
};
