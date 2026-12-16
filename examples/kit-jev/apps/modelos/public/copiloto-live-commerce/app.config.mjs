// Live Shopping Copilot — reads each live chat comment, identifies intent and product, and alerts the host.
// To adapt: replace the products (name, price, sizes), payment terms, and sample chat scripts.
const PRODUTOS = [
  { id: 'vestido_floral', nome: 'Vestido Floral Midi', preco: 'R$ 189,90', tamanhos: 'do P ao GG', curto: 'P ao GG', icone: '👗' },
  { id: 'blusa_linho', nome: 'Blusa de Linho Off-White', preco: 'R$ 129,90', tamanhos: 'do P ao G', curto: 'P ao G', icone: '👚' },
  { id: 'calca_pantalona', nome: 'Calça Pantalona Preta', preco: 'R$ 159,90', tamanhos: 'do 36 ao 46', curto: '36 ao 46', icone: '👖' },
  { id: 'jaqueta_jeans', nome: 'Jaqueta Jeans Oversized', preco: 'R$ 219,90', tamanhos: 'tamanho único, veste do 38 ao 44', curto: 'tamanho único', icone: '🧥' },
  { id: 'bolsa_palha', nome: 'Bolsa de Palha Média', preco: 'R$ 99,90', tamanhos: '32 × 24 cm, cabe celular, carteira e garrafinha', curto: '32 × 24 cm', icone: '👜' },
  { id: 'sandalia_tiras', nome: 'Sandália de Tiras Caramelo', preco: 'R$ 139,90', tamanhos: 'do 34 ao 39', curto: '34 ao 39', icone: '👡' },
];

const PARTICIPANTES = {
  bia: { nome: 'Bia (host)', avatar: '🎙️', lado: 'esq' },
  ana: { nome: 'ana.lu', avatar: '🙂', lado: 'esq' },
  carol: { nome: 'carolzinha_', avatar: '😊', lado: 'esq' },
  jessica: { nome: 'jessica.m', avatar: '😄', lado: 'esq' },
  marcia: { nome: 'marcia_rosa', avatar: '🌹', lado: 'esq' },
  leticia: { nome: 'leticia.ps', avatar: '💁', lado: 'esq' },
  promo: { nome: 'promo.da.vez', avatar: '📢', lado: 'esq' },
};
const ESPECTADORAS = Object.keys(PARTICIPANTES).filter((k) => k !== 'bia');
const INTERESSE = ['quer_comprar', 'duvida_tamanho', 'duvida_preco'];
const sistema = (texto) => ({ texto, quem: '__sistema', classe: 'sistema' });
const produtoDe = (resp) => PRODUTOS.find((p) => p.id === (resp.produto && resp.produto.choice));

export default {
  id: 'copiloto-live-commerce',
  titulo: 'Live Shopping Copilot',
  emoji: '🛍️',
  categoria: 'vendas',
  ordem: 38,
  resumo: 'It reads every live chat comment, understands "I want that one in M" and shows the right product on screen, with the line ready for the host.',
  descricao: 'During a live sale, chat moves too quickly for the host to read every comment. For each message, Jev identifies its intent (purchase, size question, price question, compliment, or spam) and which of the six products it refers to, even when someone says "that one" or "the previous one." The product card appears over the video, with ready-to-use replies based on the store’s price list.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#ff4f9a', acento2: '#ffb020' },

  contexto: {
    loja: 'Loja Lírio — moda feminina (fictícia); live de quinta à noite com a apresentadora Bia',
    produtos: PRODUTOS.map((p) => `${p.nome}: ${p.preco}, ${p.tamanhos}`),
    pagamento: 'até 3× sem juros no cartão, Pix com 5% de desconto e frete grátis acima de R$ 299',
  },

  decisoes: [
    {
      id: 'intencao', tipo: 'choice', papel: 'destaque', titulo: 'Intent',
      pergunta: 'What does this live chat comment want? Use the conversation so far to understand references such as "that one," "I want it," and "the previous one."',
      opcoes: [
        { id: 'duvida_tamanho', rotulo: 'Size question', icone: '📏', desc: 'asks about size, measurements, fit, or whether the item will fit' },
        { id: 'quer_comprar', rotulo: 'Wants to buy', icone: '🛒', tom: 'bom', desc: 'wants to buy or reserve an item, such as "I want it," "save one for me," or "send the link"' },
        { id: 'elogio', rotulo: 'Compliment', icone: '😍', desc: 'compliments the item, outfit, or host without asking for anything' },
        { id: 'duvida_preco', rotulo: 'Price question', icone: '💲', desc: 'asks about price, installments, discounts, shipping, or payment methods' },
        { id: 'spam', rotulo: 'Spam', icone: '🚫', tom: 'ruim', alerta: true, desc: 'promotes another account or store, shares a suspicious link, promises easy money, advertises a giveaway, or is unrelated to the live sale' },
        { id: 'outro', rotulo: 'Other', icone: '💬', desc: 'a greeting, general conversation, or anything else' },
      ],
    },
    {
      id: 'produto', tipo: 'choice', papel: 'destaque', titulo: 'Product',
      pergunta: 'Which product in the live sale is this comment about? The host shows one product at a time: "this one" and "the current one" refer to the latest product; "the previous one" refers to the product shown before it. Choose "none" when the comment is not about a product.',
      opcoes: [
        ...PRODUTOS.map((p) => ({ id: p.id, rotulo: p.nome, icone: p.icone, desc: `${p.nome} (${p.preco})` })),
        { id: 'nenhum', rotulo: 'No product', icone: '➖', desc: 'the comment is not about a product (for example, a greeting, a compliment to the host, or spam)' },
      ],
    },
  ],

  conversa: {
    skin: 'live',
    titulo: 'Lírio Store Live Sale',
    subtitulo: 'LIVE · 1,284 watching · Jev copilot on',
    avatar: '👗',
    participantes: PARTICIPANTES,
    analisar: ESPECTADORAS,
    voce: 'ana',
    placeholder: 'Comment as a viewer (e.g., "do you have size M?", "I want this one!")',
    ritmo: 1.5,
    tituloPlacar: 'Live Copilot',
    tituloAnalise: 'Jev reviewed each comment',
    abertura: '🔴 The live sale has started · the copilot reads each comment and alerts Bia',
    riscar: { decisao: 'intencao', opcoes: ['spam'] },

    // Host alerts use the store's listed prices and sizes; Jev only selects intent and product.
    responder(resp, fala) {
      const i = resp.intencao && resp.intencao.choice;
      const p = produtoDe(resp);
      const quem = (PARTICIPANTES[fala.quem] || {}).nome || 'alguém';
      if (i === 'spam') return sistema('🚫 Spam comment hidden from chat.');
      if (i === 'duvida_preco') return sistema(p ? `💲 Suggested reply for Bia: ${p.nome} costs ${p.preco}; up to 3 interest-free installments, or 5% off with Pix.` : '💲 Suggested reply for Bia: up to 3 interest-free installments, 5% off with Pix, and free shipping over R$ 299.');
      if (!p) return null;
      if (i === 'quer_comprar') return sistema(`🛒 Order from ${quem}: ${p.nome} (${p.preco}). Purchase link pinned in chat.`);
      if (i === 'duvida_tamanho') return sistema(`📏 Suggested reply for Bia: ${p.nome}, ${p.tamanhos}.`);
      return null;
    },

    // Product card overlay with order and interested-viewer counts.
    produtoLive(resp, fala, ctx, estado) {
      const i = resp.intencao && resp.intencao.choice;
      const p = produtoDe(resp);
      if (p && INTERESSE.includes(i)) {
        estado.interesse = estado.interesse || {};
        estado.pedidos = estado.pedidos || {};
        estado.interesse[p.id] = (estado.interesse[p.id] || 0) + 1;
        if (i === 'quer_comprar') estado.pedidos[p.id] = (estado.pedidos[p.id] || 0) + 1;
        const n = estado.pedidos[p.id] || 0, k = estado.interesse[p.id];
        estado.cartao = `<span style="font-size:30px;line-height:1">${p.icone}</span><div><b>${p.nome}</b>${p.preco} · ${p.curto}<br><small>🛒 ${n} ${n === 1 ? 'order' : 'orders'} · 🔥 ${k} ${k === 1 ? 'interested viewer' : 'interested viewers'}</small></div>`;
      }
      return estado.cartao || null;
    },
  },

  roteiros: [
    {
      titulo: 'Floral dress',
      falas: [
        { quem: 'bia', texto: 'Boa noite, meninas! Primeira peça: o Vestido Floral Midi, tecido leve e forrado, perfeito pra primavera 🌸', depois: 1200 },
        { quem: 'ana', texto: 'que lindoooo 😍😍', depois: 1800, esperado: { intencao: 'elogio' } },
        { quem: 'carol', texto: 'tem no 46? uso GG', depois: 1800, esperado: { intencao: 'duvida_tamanho', produto: 'vestido_floral' } },
        { quem: 'promo', texto: 'Ganhe R$ 500 por dia no celular 👉 bit.ly/ganhe-ja', depois: 1800, esperado: { intencao: 'spam', produto: 'nenhum' } },
        { quem: 'jessica', texto: 'quanto tá? dá pra parcelar?', depois: 1800, esperado: { intencao: 'duvida_preco', produto: 'vestido_floral' } },
        { quem: 'marcia', texto: 'EU QUERO! separa um M pra mim', depois: 1800, esperado: { intencao: 'quer_comprar', produto: 'vestido_floral' } },
      ],
    },
    {
      titulo: 'Product switch',
      falas: [
        { quem: 'bia', texto: 'Saiu o vestido, agora a Bolsa de Palha Média 👜 cabe celular, carteira e garrafinha!', depois: 1200 },
        { quem: 'leticia', texto: 'a bolsa é linda, mas eu quero o vestido de antes, ainda tem?', depois: 1800, esperado: { intencao: 'quer_comprar', produto: 'vestido_floral' } },
        { quem: 'carol', texto: 'qual o tamanho da bolsa? cabe notebook?', depois: 1800, esperado: { intencao: 'duvida_tamanho', produto: 'bolsa_palha' } },
        { quem: 'jessica', texto: 'manda o link da bolsa!!', depois: 1800, esperado: { intencao: 'quer_comprar', produto: 'bolsa_palha' } },
        { quem: 'marcia', texto: 'Bia, você tá maravilhosa hoje 💖', depois: 1800, esperado: { intencao: 'elogio', produto: 'nenhum' } },
        { quem: 'ana', texto: 'aceita pix? tem desconto?', depois: 1800, esperado: { intencao: 'duvida_preco' } },
      ],
    },
    {
      titulo: 'Busy chat',
      falas: [
        { quem: 'bia', texto: 'Última peça da noite: Calça Pantalona Preta, do 36 ao 46! Quem levar a calça ganha frete grátis 🖤', depois: 1200 },
        { quem: 'ana', texto: 'qro 2 no 40', depois: 1800, esperado: { intencao: 'quer_comprar', produto: 'calca_pantalona' } },
        { quem: 'promo', texto: 'Sigam @promo.da.vez pra concorrer a um celular novo 🎁', depois: 1800, esperado: { intencao: 'spam', produto: 'nenhum' } },
        { quem: 'carol', texto: 'uso 38 na calça jeans, levo 38 ou 40 nessa?', depois: 1800, esperado: { intencao: 'duvida_tamanho', produto: 'calca_pantalona' } },
        { quem: 'jessica', texto: 'a sandália caramelo ainda tem no 37?', depois: 1800, esperado: { intencao: 'duvida_tamanho', produto: 'sandalia_tiras' } },
        { quem: 'leticia', texto: 'boa noite gente, cheguei agora 👋', depois: 1800, esperado: { intencao: 'outro', produto: 'nenhum' } },
      ],
    },
  ],
};
