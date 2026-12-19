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
  marcas: ['instant', 'threshold', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#fb923c', acento2: '#facc15' },
  origem: 'planned in PLANO-INTENCOES-E-CAIXA (ideas 26 and 27)',

  contexto: {
    loja: 'Ponto Esportivo, a neighborhood sporting goods store in Campinas',
    produtos: PRODUTOS.map((p) => `${p.nome} (${p.preco}): for ${p.serve}`),
    regra: 'At most one suggestion at a time, and only when it helps the customer. Customers who are complaining or in a hurry see no offer.',
  },

  decisoes: [
    {
      id: 'sugestao', tipo: 'choice', papel: 'destaque', titulo: 'Suggestion',
      pergunta: 'Based on what the customer is buying and said in the conversation (sport, problem, need), which product would be the most useful addition? If the customer mentioned a problem (blisters, shin pain, foggy goggles…), choose the product that solves it. Choose "none" if nothing in the list fits, they already have it or just declined it, or there is not enough information yet.',
      opcoes: () => [
        ...PRODUTOS.map((p) => ({ id: p.id, rotulo: p.nome, icone: p.emoji, desc: `${p.nome}: for ${p.serve}` })),
        { id: 'nenhum', rotulo: 'None', icone: '🚫', desc: 'nothing in the list fits what the customer is buying or said, they already have it or declined it, or there is not enough information yet' },
      ],
    },
    {
      id: 'hora_de_sugerir', tipo: 'noul', titulo: 'Time to suggest?', rotuloSim: 'show now', rotuloNao: 'hold', tom: 'bom', limiar: LIMIAR_HORA,
      pergunta: 'Is now a good time to show a product suggestion on the customer display? Store rule: the answer is YES whenever the customer is calm and talking about the purchase (choosing a product, saying how they will use it, mentioning an issue such as blisters or foggy goggles, or the clerk asking if they need anything else). The answer is NO only when: (1) the customer is complaining about the store, product, or service; (2) they are in a hurry; (3) they just declined an offer; (4) they are still choosing between products.',
    },
    {
      id: 'pedido_mudou', tipo: 'noul', papel: 'contador', titulo: 'Order changes', rotuloSim: 'changed', rotuloNao: 'same', tom: 'medio', quem: ['cliente'],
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
      cliente: { nome: 'Customer', avatar: '🙂', lado: 'esq' },
      vendedor: { nome: 'Seller', avatar: '🧑🏽‍💼', lado: 'dir' },
    },
    analisar: ['cliente', 'vendedor'],
    voce: 'cliente',
    escolherQuem: true,
    placeholder: 'Speak as the customer (e.g., "I will take this volleyball")',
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
      titulo: 'Running shoes',
      falas: [
        { quem: 'cliente', texto: 'Hi! I will take these blue running shoes, size 41.', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'vendedor', texto: 'Great choice! Are you running on the street or on the treadmill?' },
        { quem: 'cliente', texto: 'On the street, I am just starting. But last time I got blisters all over my feet.', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'cliente', texto: 'Oh, can you change it to 42, please? The 41 was a bit tight.', esperado: { sugestao: 'meia_antibolha', pedido_mudou: true } },
        { quem: 'vendedor', texto: 'Changed! Do you want anything else?', esperado: { sugestao: 'meia_antibolha', hora_de_sugerir: true } },
      ],
    },
    {
      titulo: 'Exchange in a hurry',
      falas: [
        { quem: 'cliente', texto: 'Sir, the sole of these cleats came off in two weeks. I want an exchange.', esperado: { hora_de_sugerir: false } },
        { quem: 'vendedor', texto: 'Oh, sorry! I will do the exchange right now.' },
        { quem: 'cliente', texto: 'Quick, please, my son\'s game is at three.', esperado: { hora_de_sugerir: false, pedido_mudou: false } },
        { quem: 'cliente', texto: 'It can be the same one, just size 36. His foot grew.', esperado: { pedido_mudou: true } },
        { quem: 'cliente', texto: 'Thanks! Now, calmly: he keeps complaining that he gets kicked in the shin.', esperado: { sugestao: 'caneleira', hora_de_sugerir: true, pedido_mudou: false } },
      ],
    },
    {
      titulo: 'Swim goggles',
      falas: [
        { quem: 'cliente', texto: 'Hi, I want these swim goggles. I started swimming at the club.', esperado: { sugestao: ['touca_silicone', 'antiembacante'], hora_de_sugerir: true, pedido_mudou: false } },
        { quem: 'vendedor', texto: 'Nice! Do you want to take a swim cap too?' },
        { quem: 'cliente', texto: 'No, thanks. Just the goggles.', esperado: { sugestao: ['nenhum', 'antiembacante'], hora_de_sugerir: false, pedido_mudou: false } },
        { quem: 'cliente', texto: 'But tell me something: do these fog up? My old ones fogged up all the time.', esperado: { sugestao: 'antiembacante', hora_de_sugerir: true, pedido_mudou: false } },
      ],
    },
  ],
};
