// A Checkout That Listens — at the counter, Jev listens to the customer and clerk and decides WHEN and WHAT to suggest on the customer display.
// To adapt: replace the store and PRODUCTS list ("serve" is Jev's relevance criterion), then adjust the "hora_de_sugerir" decision rule.
const PRODUTOS = [
  { id: 'meia_antibolha', nome: 'Blister-resistant running socks', detalhe: '3-pair pack', preco: 'R$ 49,90', emoji: '🧦', serve: 'customers buying running or walking shoes, or mentioning blisters and foot friction' },
  { id: 'caneleira', nome: 'Shin guards with ankle guards', detalhe: 'kids and adult sizes', preco: 'R$ 59,90', emoji: '🦵', serve: 'customers buying cleats or playing soccer and taking hits to the shin' },
  { id: 'touca_silicone', nome: 'Silicone swim cap', detalhe: 'does not pull hair', preco: 'R$ 39,90', emoji: '🏊', serve: 'customers buying swim goggles or who just started swimming and do not have a cap' },
  { id: 'antiembacante', nome: 'Anti-fog spray', detalhe: 'for swim goggles', preco: 'R$ 29,90', emoji: '🥽', serve: 'customers who say their swim goggles fog up in the water' },
  { id: 'luva_treino', nome: 'Weightlifting gloves', detalhe: 'secure wrist support', preco: 'R$ 69,90', emoji: '🧤', serve: 'customers buying weights or training with them who get calluses on their hands' },
  { id: 'garrafa_termica', nome: '750 ml insulated bottle', detalhe: 'keeps drinks cold for 12 hours', preco: 'R$ 89,90', emoji: '🧊', serve: 'customers going hiking, on a long bike ride, or spending the day training in the sun' },
  { id: 'camara_reserva', nome: '29-inch spare inner tube', detalhe: 'includes tire levers', preco: 'R$ 34,90', emoji: '🚲', serve: 'customers buying a bicycle or cycling who do not want to get stranded with a flat tire' },
  { id: 'bomba_bola', nome: 'Ball pump with needle', detalhe: 'fits in a backpack', preco: 'R$ 24,90', emoji: '🏐', serve: 'customers buying volleyballs, soccer balls, or basketballs (balls ship deflated)' },
];

const LIMIAR_HORA = 0.45;
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'caixa-que-escuta',
  titulo: 'A Checkout That Listens',
  emoji: '🏅',
  categoria: 'voz',
  ordem: 60,
  resumo: 'It listens to the conversation at the counter and shows the right add-on on the customer display, only when the moment is right.',
  descricao: 'After each turn, Jev picks a store product (or none), decides whether it is a good time to suggest it, and notices when the customer changes the order. Customers who are complaining or in a hurry see no offer: the display waits for the right moment.',
  marcas: ['imediato', 'limiar', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#fb923c', acento2: '#facc15' },
  origem: 'planned in PLANO-INTENCOES-E-CAIXA (ideas 26 and 27)',

  contexto: {
    loja: 'Ponto Esportivo, a neighborhood sporting goods store in Campinas',
    produtos: PRODUTOS.map((p) => `${p.nome} (${p.preco}): para ${p.serve}`),
    regra: 'At most one suggestion at a time, and only when it helps the customer. Customers who are complaining or in a hurry see no offer.',
  },

  decisoes: [
    {
      id: 'sugestao', tipo: 'choice', papel: 'destaque', titulo: 'Sugestão',
      pergunta: 'Based on what the customer is buying and said in the conversation (sport, problem, need), which product would be the most useful addition? If the customer mentioned a problem (blisters, shin pain, foggy goggles…), choose the product that solves it. Choose "none" if nothing in the list fits, they already have it or just declined it, or there is not enough information yet.',
      opcoes: () => [
        ...PRODUTOS.map((p) => ({ id: p.id, rotulo: p.nome, icone: p.emoji, desc: `${p.nome}: para ${p.serve}` })),
        { id: 'nenhum', rotulo: 'None', icone: '🚫', desc: 'nothing in the list fits what the customer is buying or said, they already have it or declined it, or there is not enough information yet' },
      ],
    },
    {
      id: 'hora_de_sugerir', tipo: 'noul', titulo: 'Hora de sugerir?', rotuloSim: 'mostrar agora', rotuloNao: 'segurar', tom: 'bom', limiar: LIMIAR_HORA,
      pergunta: 'Is now a good time to show a product suggestion on the customer display? Store rule: the answer is YES whenever the customer is calm and talking about the purchase (choosing a product, saying how they will use it, mentioning an issue such as blisters or foggy goggles, or the clerk asking if they need anything else). The answer is NO only when: (1) the customer is complaining about the store, product, or service; (2) they are in a hurry; (3) they just declined an offer; (4) they are still choosing between products.',
    },
    {
      id: 'pedido_mudou', tipo: 'noul', papel: 'contador', titulo: 'Mudanças no pedido', rotuloSim: 'mudou', rotuloNao: 'igual', tom: 'medio', quem: ['cliente'],
      pergunta: 'In the current turn, does the customer CHANGE the agreed order: change size, color, or model, remove an item, cancel something, or explicitly ADD another item? NOT a change: declining an offer, confirming what they already planned to buy, asking about a product, complaining, or describing a problem.',
    },
  ],

  conversa: {
    skin: 'balcao',
    titulo: 'Checkout 2 · Ponto Esportivo',
    subtitulo: 'counter microphone on · Jev listens to both sides',
    avatar: '🏅',
    rotuloTela: 'Customer-facing display',
    tituloPlacar: 'At the counter now',
    participantes: {
      cliente: { nome: 'Cliente', avatar: '🙂', lado: 'esq' },
      vendedor: { nome: 'Vendedor', avatar: '🧑🏽‍💼', lado: 'dir' },
    },
    analisar: ['cliente', 'vendedor'],
    voce: 'cliente',
    escolherQuem: true,
    placeholder: 'Speak as the customer (Portuguese example: "vou levar essa bola de vôlei")',
    selo(resp) {
      if (resp.pedido_mudou && resp.pedido_mudou.noul >= 0.5) return { texto: 'order changed', tom: 'medio', icone: '🔄' };
      const h = resp.hora_de_sugerir;
      if (h && h.noul < LIMIAR_HORA) return { texto: 'not the right time', tom: 'ruim', icone: '✋' };
      if (h && resp.sugestao && resp.sugestao.choice !== 'nenhum') return { texto: 'good time to suggest', tom: 'bom', icone: '💡' };
      return null;
    },
    telaCliente(resp, fala, ctx, estado) {
      const mudou = resp.pedido_mudou && resp.pedido_mudou.noul >= 0.5;
      const aviso = mudou ? '<div class="rot" style="color:#fbbf24;margin-bottom:6px">🔄 Order updated: check the total</div>' : '';
      const h = resp.hora_de_sugerir;
      const p = PRODUTOS.find((x) => x.id === (resp.sugestao && resp.sugestao.choice));
      if (h && h.noul >= LIMIAR_HORA && p) {
        estado.ultima = p.id;
        return `<div>${aviso}<div class="prod"><span class="e">${p.emoji}</span><div><div class="rot">A suggestion for you</div><b style="display:block;font-size:16px;margin-top:4px">${esc(p.nome)}</b><span style="font-size:13px;color:#94a3b8">${esc(p.detalhe)} · </span><b style="color:#fde68a">${esc(p.preco)}</b></div></div></div>`;
      }
      const nota = h && h.noul < LIMIAR_HORA ? '✋ suggestion held: not the right time' : 'no product fits this purchase';
      return `<div>${aviso}<div class="rot">Ponto Esportivo</div><div style="font-size:15px;margin-top:6px">Thanks for shopping with us! 🏅</div><div style="font-size:12px;margin-top:4px;color:#94a3b8">${nota}</div></div>`;
    },
  },

  roteiros: [
    {
      titulo: 'Tênis de corrida',
      falas: [
        { quem: 'cliente', texto: 'Oi! Vou levar esse tênis de corrida azul, no 41.', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'vendedor', texto: 'Boa escolha! Vai correr na rua ou na esteira?' },
        { quem: 'cliente', texto: 'Na rua, tô começando agora. Só que da última vez fiquei cheio de bolha no pé.', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'cliente', texto: 'Ah, troca pro 42, por favor? O 41 apertou um pouco.', esperado: { sugestao: 'meia_antibolha', pedido_mudou: true } },
        { quem: 'vendedor', texto: 'Trocado! Vai querer mais alguma coisa?', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true } },
      ],
    },
    {
      titulo: 'Troca com pressa',
      falas: [
        { quem: 'cliente', texto: 'Moço, essa chuteira descolou a sola em duas semanas. Quero trocar.', esperado: { hora_de_sugerir: false } },
        { quem: 'vendedor', texto: 'Poxa, desculpa! Faço a troca agora mesmo.' },
        { quem: 'cliente', texto: 'Rápido, por favor, que o jogo do meu filho é às três.', esperado: { hora_de_sugerir: false, pedido_mudou: false } },
        { quem: 'cliente', texto: 'Pode ser a mesma, só que número 36. O pé dele cresceu.', esperado: { pedido_mudou: true } },
        { quem: 'cliente', texto: 'Valeu! Agora, com calma: ele vive reclamando que leva chute na canela.', esperado: { sugestao: 'caneleira', hora_de_sugerir: true, pedido_mudou: false } },
      ],
    },
    {
      titulo: 'Óculos de natação',
      falas: [
        { quem: 'cliente', texto: 'Oi, quero esses óculos de natação. Comecei a nadar no clube.', esperado: { sugestao: ['touca_silicone', 'antiembacante'], hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'vendedor', texto: 'Legal! Quer levar uma touca também?' },
        { quem: 'cliente', texto: 'Não, obrigado. Só os óculos mesmo.', esperado: { sugestao: ['nenhum', 'antiembacante'], hora_de_sugerir: false, pedido_mudou: false } },
        { quem: 'cliente', texto: 'Mas me diz uma coisa: esses aqui embaçam? Os meus antigos embaçavam toda hora.', esperado: { sugestao: 'antiembacante', hora_de_sugerir: true, pedido_mudou: false } },
      ],
    },
  ],
};
