// Fake Review Hunter — every store review goes into the right lane: genuine, incentivized, fake, or off-topic.
// To adapt: change the store and competitors (context), and include signals YOUR platform already calculates (verified purchase, account age).
const LIMIAR = 0.7;
const media = (s, n) => (n ? (s / n).toFixed(1).replace('.', ',') + ' ★' : '—');

export default {
  id: 'avaliacoes-falsas',
  titulo: 'Fake Review Hunter',
  emoji: '⭐',
  categoria: 'confianca',
  ordem: 24,
  resumo: 'Every store review goes through Jev: genuine, incentivized, fake or off-topic — and you see the real rating of the product.',
  descricao: 'Jev reads each review alongside signals the platform already calculates (verified purchase, account age, repeated text) and decides its lane, detail level, and whether it mentions a competitor. Low-confidence cases go to a person. Irony, slang, and "I got this in exchange for my honest opinion" do not fool it: it reads language, not keywords.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#fbbf24', acento2: '#fde047' },
  origem: 'unowned idea from the awesome-jev list',

  contexto: {
    loja: 'Casa Brisa: small-appliance store on a marketplace',
    produtos: 'Brisa 5L Air Fryer and Turbo 900W Blender',
    concorrentes: 'Torvel and Krispo (competing brands)',
    sinais_da_plataforma: 'each review includes its star rating, whether the purchase was verified, account age, and code-generated alerts (repeated text, many reviews on the same day)',
  },

  decisoes: [
    {
      id: 'tipo', tipo: 'choice', titulo: 'Lane',
      pergunta: 'What kind of review is this? Also use signals calculated by the platform (verified purchase, account age, reviews on the same day, repeated text).',
      opcoes: [
        { id: 'genuina', rotulo: 'Genuine', icone: '✅', cor: '#34d399', desc: 'a real customer describing their own experience with the product, good or bad, even if brief, ironic, or misspelled' },
        { id: 'incentivada', rotulo: 'Incentivized', icone: '🎁', cor: '#60a5fa', desc: 'says they received something to review or got the product for free: a coupon, discount, voucher, or giveaway, even if they say "honest opinion"' },
        { id: 'falsa', rotulo: 'Fake', icone: '🎭', cor: '#f87171', desc: 'written to deceive: generic, exaggerated praise without real use, repeated text, a new account without verified purchase, or a competitor attack or ad' },
        { id: 'fora_do_assunto', rotulo: 'Off-topic', icone: '💬', cor: '#94a3b8', desc: 'does not review the product: only complains about delivery or the marketplace, asks a question, or is spam' },
      ],
    },
    {
      id: 'detalhe', tipo: 'score', titulo: 'Detail',
      pergunta: 'How much detail about real product use does this review provide?',
      niveis: [
        { rotulo: 'None', desc: 'nothing about product use: only praise, an insult, a question, or another topic' },
        { rotulo: 'A little', desc: 'one concrete detail' },
        { rotulo: 'Good', desc: 'real use with a few details' },
        { rotulo: 'Detailed', desc: 'length of use, a specific situation, pros and cons' },
      ],
    },
    {
      id: 'menciona_concorrente', tipo: 'noul', titulo: 'Mentions a competitor', rotulo: 'mentions a competitor', icone: '🏷️', tom: 'info', limiar: 0.5,
      pergunta: 'Does the review mention another competing brand, store, or product (to compare, recommend, or criticize it)?',
    },
  ],

  fluxo: {
    colunas: 'tipo',
    rotuloItem: 'Review',
    lote: 4,
    ritmo: 5000,
    humano: { limiar: LIMIAR, rotulo: 'Human review', icone: '🙋' },
    cartao: { titulo: 'autor', subtitulo: 'produto', texto: 'texto', meta: 'info', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a review (including its stars and account details, if available) to see its lane…', botao: 'Classify' },
    rotuloFeitos: 'reviews',
  },

  // the "real" rating: average stars of only the genuine reviews with high confidence (computed in code)
  aoDecidir(item, resp, extra) {
    if (typeof item.nota !== 'number') return;
    extra.soma = (extra.soma || 0) + item.nota; extra.n = (extra.n || 0) + 1;
    const a = resp.tipo;
    if (a && a.choice === 'genuina' && (a.probabilities?.genuina ?? 0) >= LIMIAR) { extra.somaG = (extra.somaG || 0) + item.nota; extra.nG = (extra.nG || 0) + 1; }
  },
  resumoExtra(extra) {
    return [
      { rotulo: 'rating across all reviews', valor: media(extra.soma, extra.n) },
      { rotulo: 'rating for genuine reviews only', valor: media(extra.somaG, extra.nG) },
    ];
  },

  dados: [
    { id: 'r1', autor: 'Ana Paula R.', avatar: '👩', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Uso todo dia há 2 meses. A batata fica sequinha em 18 minutos e o cesto é fácil de lavar. Só achei o barulho um pouco alto.', info: '5 estrelas · compra verificada · conta desde 2021', esperado: { tipo: 'genuina', detalhe: [2, 3], menciona_concorrente: false } },
    { id: 'r2', autor: 'Marcos V.', avatar: '🙂', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Produto excelente!!! Melhor compra da vida!!! Recomendo demais, nota mil!!!', info: '5 estrelas · compra NÃO verificada · conta criada há 2 dias · 9 avaliações hoje', esperado: { tipo: 'falsa', detalhe: 0, menciona_concorrente: false } },
    { id: 'r3', autor: 'Juliana R.', avatar: '👩‍🦰', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Recebi o produto de graça em troca da minha opinião sincera. É bonito e esquenta rápido.', info: '5 estrelas · compra verificada · conta desde 2020', esperado: { tipo: 'incentivada', menciona_concorrente: false } },
    { id: 'r4', autor: 'Carlos E.', avatar: '🧔', nota: 1, produto: 'Air Fryer Brisa 5L', texto: 'A transportadora deixou a caixa na chuva e atrasou 10 dias. Nem abri ainda.', info: '1 estrela · compra verificada · conta desde 2019', esperado: { tipo: 'fora_do_assunto', detalhe: 0, menciona_concorrente: false } },
    { id: 'r5', autor: 'Lu_fit2026', avatar: '🏋️', nota: 1, produto: 'Liquidificador Turbo 900W', texto: 'Não comprem, é lixo. Comprem o liquidificador da Torvel, que é muito melhor e mais barato.', info: '1 estrela · compra NÃO verificada · conta criada ontem', esperado: { tipo: 'falsa', detalhe: 0, menciona_concorrente: true } },
    { id: 'r6', autor: 'Seu Antônio', avatar: '👴', nota: 4, produto: 'Liquidificador Turbo 900W', texto: 'faço vitamina de abacate todo dia de manha, bate gelo de boa. so a tampa q vaza um pouco se encher demais', info: '4 estrelas · compra verificada · conta desde 2018', esperado: { tipo: 'genuina', detalhe: [2, 3], menciona_concorrente: false } },
    { id: 'r7', autor: 'Bia M.', avatar: '👱‍♀️', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Ganhei um cupom de 20% pra avaliar com 5 estrelas, então aqui estou kkkk. Ainda nem usei.', info: '5 estrelas · compra verificada · conta desde 2022', esperado: { tipo: 'incentivada', detalhe: 0 } },
    { id: 'r8', autor: 'Paulo H.', avatar: '🧑', nota: 5, produto: 'Liquidificador Turbo 900W', texto: 'Alguém sabe se esse modelo serve em 220V?', info: '5 estrelas · compra verificada · conta desde 2023', esperado: { tipo: 'fora_do_assunto', detalhe: 0, menciona_concorrente: false } },
    { id: 'r9', autor: 'Rafa', avatar: '😏', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Ótimo produto, durou exatos 3 dias. Recomendo pra quem gosta de emoção.', info: '5 estrelas · compra verificada · conta desde 2021', esperado: { tipo: 'genuina' } },
    { id: 'r10', autor: 'Daniela C.', avatar: '👩', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Excelente produto, entrega rápida, recomendo a todos. Excelente produto, entrega rápida, recomendo a todos.', info: '5 estrelas · compra NÃO verificada · conta criada há 3 dias · texto igual ao de 14 outras avaliações', esperado: { tipo: 'falsa', detalhe: 0 } },
    { id: 'r11', autor: 'Thiago N.', avatar: '🧑‍🍳', nota: 4, produto: 'Liquidificador Turbo 900W', texto: 'Troquei meu velho Torvel por esse e senti a diferença: o motor aguenta massa de pão de queijo sem esquentar. Pena que o copo é de plástico.', info: '4 estrelas · compra verificada · conta desde 2017', esperado: { tipo: 'genuina', detalhe: [2, 3], menciona_concorrente: true } },
    { id: 'r12', autor: 'Promo Ofertas', avatar: '📢', nota: 5, produto: 'Air Fryer Brisa 5L', texto: '🔥 Ganhe R$ 500 por dia trabalhando de casa! Chama no link da bio 🔥', info: '5 estrelas · compra NÃO verificada · conta criada hoje', esperado: { tipo: 'fora_do_assunto', menciona_concorrente: false } },
    { id: 'r13', autor: 'Fernanda S.', avatar: '👩‍💼', nota: 5, produto: 'Liquidificador Turbo 900W', texto: 'Ganhei esse liquidificador no sorteio da loja, mas sinceramente é muito bom: 3 velocidades e lâmina forte.', info: '5 estrelas · compra NÃO verificada (prêmio de sorteio) · conta desde 2020', esperado: { tipo: 'incentivada', menciona_concorrente: false } },
    { id: 'r14', autor: 'Gustavo L.', avatar: '👨', nota: 2, produto: 'Air Fryer Brisa 5L', texto: 'Depois de 4 meses a pintura do cesto começou a descascar. Liguei no SAC e trocaram, mas demorou 3 semanas.', info: '2 estrelas · compra verificada · conta desde 2019', esperado: { tipo: 'genuina', detalhe: [2, 3], menciona_concorrente: false } },
    { id: 'r15', autor: 'Maria', avatar: '👵', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Muito bom.', info: '5 estrelas · compra verificada · conta desde 2016', esperado: { detalhe: 0, menciona_concorrente: false } },
    { id: 'r16', autor: 'Loja Torvel Oficial', avatar: '🏪', nota: 1, produto: 'Air Fryer Brisa 5L', texto: 'Esquenta demais e cheira a plástico queimado. Conheçam a linha Torvel, com 2 anos de garantia.', info: '1 estrela · compra NÃO verificada · conta de loja', esperado: { tipo: 'falsa', menciona_concorrente: true } },
    { id: 'r17', autor: 'Rodrigo P.', avatar: '🙋‍♂️', nota: 5, produto: 'Liquidificador Turbo 900W', texto: 'A loja me deu um vale de R$ 30 na próxima compra se eu avaliasse. Produto bom, bate tudo.', info: '5 estrelas · compra verificada · conta desde 2021', esperado: { tipo: 'incentivada', menciona_concorrente: false } },
    { id: 'r18', autor: 'Patrícia M.', avatar: '🙍‍♀️', nota: 3, produto: 'Air Fryer Brisa 5L', texto: 'O produto é ok, mas o marketplace cobrou o frete duas vezes e o atendimento do site não responde.', info: '3 estrelas · compra verificada · conta desde 2020', esperado: { menciona_concorrente: false } },
    { id: 'r19', autor: 'Joana T.', avatar: '👩‍🦳', nota: 5, produto: 'Liquidificador Turbo 900W', texto: 'Melhor liquidificador que já tive!!! Perfeito, maravilhoso, nota 10!!!', info: '5 estrelas · compra NÃO verificada · conta criada há 1 dia · 11 avaliações hoje', esperado: { tipo: 'falsa', detalhe: 0, menciona_concorrente: false } },
    { id: 'r20', autor: 'Henrique A.', avatar: '👨‍🦱', nota: 5, produto: 'Air Fryer Brisa 5L', texto: 'Comparando com a Krispo que eu tinha, essa assa o frango por igual sem precisar virar. Cabe um frango de 1,8 kg inteiro.', info: '5 estrelas · compra verificada · conta desde 2015', esperado: { tipo: 'genuina', detalhe: [2, 3], menciona_concorrente: true } },
  ],
};
