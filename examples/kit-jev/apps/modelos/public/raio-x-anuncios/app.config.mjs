// Competitor Ads X-Ray — each ad goes to the lane of its sales angle, with the hook type and the aggressiveness.
// To adapt: paste your competitors active ads into "dados" and change "sua_marca" in the context. The summary shows the saturated angle and the forgotten one.
const ANGULOS = [
  { id: 'dor', rotulo: 'Pain', icone: '😣', cor: '#f87171', desc: 'talks about the customer problem, annoyance or fear (heartburn, bad coffee, money thrown away, sleep)' },
  { id: 'desejo', rotulo: 'Desire', icone: '✨', cor: '#f472b6', desc: 'paints the good experience the customer wants to live (aroma, morning ritual, pleasure, comfort)' },
  { id: 'prova_social', rotulo: 'Social proof', icone: '👥', cor: '#60a5fa', desc: 'number of customers, reviews, stars, customer testimonial or "best seller"' },
  { id: 'oferta_urgencia', rotulo: 'Offer and urgency', icone: '⏰', cor: '#fbbf24', desc: 'discount, low price, free gift, free shipping, deadline ending or limited stock' },
  { id: 'autoridade', rotulo: 'Authority', icone: '🎓', cor: '#a78bfa', desc: 'expert, champion, award, certification, technical score or generations of tradition' },
  { id: 'curiosidade', rotulo: 'Curiosity', icone: '🧩', cor: '#2dd4bf', desc: 'secret, common mistake or revelation only solved by clicking ("the reason will surprise you")' },
  { id: 'outro', rotulo: 'Does not sell', icone: '📎', cor: '#64748b', desc: 'does not sell the product: job opening, store notice, announcement' },
];
const GANCHOS = [
  { id: 'pergunta', rotulo: 'question', icone: '❓', desc: 'the first sentence ends with a question mark' },
  { id: 'numero', rotulo: 'number', icone: '🔢', desc: 'the first sentence starts with a number, a percentage or a price' },
  { id: 'historia', rotulo: 'story', icone: '📖', desc: 'the first sentence tells a scene or someone’s story (me, him, Dona Lúcia, my grandfather)' },
  { id: 'polemica', rotulo: 'controversy', icone: '🔥', desc: 'the first sentence goes against common sense, tells you to stop a habit or attacks a product ("stop…", "it is the worst thing…")' },
  { id: 'promessa', rotulo: 'promise', icone: '🎯', desc: 'the first sentence promises the reader a result or an experience ("wake up with…", "take…", "have…")' },
  { id: 'direto', rotulo: 'straight', icone: '➡️', desc: 'no hook: starts with the brand name, the offer, a notice or "we are hiring"' },
];
const LIMIAR_MISTO = 0.7;  // below this confidence the ad goes to "Mixed angle" and does not enter the count
const nome = (lista, id) => { const o = lista.find((x) => x.id === id); return o ? `${o.icone} ${o.rotulo}` : id; };

export default {
  id: 'raio-x-anuncios',
  titulo: 'Competitor Ad X-Ray',
  emoji: '🔬',
  categoria: 'vendas',
  ordem: 27,
  resumo: 'Paste competitor ads and see which angle everyone uses, which nobody uses, and what hook opens each one.',
  descricao: 'Jev reads every ad and decides the sales angle (the lane), the hook type of the first sentence and the aggressiveness level. With dozens of ads per minute, the final summary shows the saturated angle and the forgotten one, which is where your brand can come in.',
  marcas: ['volume', 'closed list', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#c026d3', acento2: '#f472b6' },

  contexto: {
    sua_marca: 'Torra Clara — specialty coffee by subscription (this is our brand; the ads below are from competitors)',
    objetivo: 'find out the angle everyone uses (saturated) and the one nobody uses (opportunity) before the next campaign',
  },

  decisoes: [
    {
      id: 'angulo', tipo: 'choice', titulo: 'Sales angle',
      pergunta: 'What is the MAIN angle of this ad, that is, the argument that weighs most to convince whoever reads it? If the ad mixes two angles, choose the one that takes up more of the text. An ad that does not sell the product (job opening, store notice) → outro.',
      opcoes: ANGULOS,
    },
    {
      id: 'gancho', tipo: 'choice', titulo: 'Hook',
      pergunta: 'Look only at the FIRST sentence of the ad text. What kind of hook does it use? Rules, in this order: ends with "?" → pergunta; starts with a number, a percentage or a price → numero; tells a scene or someone case → historia; goes against common sense, tells you to stop a habit or attacks a product → polemica; promises the reader a result or an experience → promessa; starts with the brand, the offer, a notice or "we are hiring" → direto.',
      opcoes: GANCHOS,
    },
    {
      id: 'agressividade', tipo: 'score', titulo: 'Aggressiveness',
      pergunta: 'How aggressive is this ad in the pressure it puts on whoever reads it?',
      niveis: [
        { rotulo: 'soft', desc: 'informs, tells or invites, with no pressure' },
        { rotulo: 'moderate', desc: 'asks for action or mentions a deadline, but without exaggeration' },
        { rotulo: 'aggressive', desc: 'strong pressure: ALL CAPS, "last chance", countdown, few units' },
        { rotulo: 'shrill', desc: 'exaggerated fear, attack on a product or absurd promise' },
      ],
    },
  ],

  fluxo: {
    colunas: 'angulo',
    rotuloItem: 'Ad',
    lote: 4,
    ritmo: 3600,
    humano: { limiar: LIMIAR_MISTO, rotulo: 'Mixed angle', icone: '🔀' },
    cartao: { titulo: 'marca', subtitulo: 'formato', texto: 'texto', meta: 'ativo' },
    entrada: { placeholder: 'Paste here the text of an ad (yours or a competitor) and see the angle and the hook…', botao: 'Analyze' },
    rotuloFeitos: 'ads',
    rotuloFila: 'Active competitor ads',
  },
  textoItem: (a) => `${a.marca} · ${a.formato}\nAd text: ${a.texto}`,

  aoDecidir(item, resp, extra) {
    extra.angulos = extra.angulos || {}; extra.ganchos = extra.ganchos || {};
    const a = resp.angulo;
    if (a && (a.probabilities[a.choice] || 0) >= LIMIAR_MISTO) extra.angulos[a.choice] = (extra.angulos[a.choice] || 0) + 1;
    if (resp.gancho) extra.ganchos[resp.gancho.choice] = (extra.ganchos[resp.gancho.choice] || 0) + 1;
  },
  resumoExtra(extra) {
    const vendem = ANGULOS.filter((a) => a.id !== 'outro').map((a) => [a.id, (extra.angulos || {})[a.id] || 0]);
    if (!vendem.some((x) => x[1])) return [];
    const ordem = vendem.slice().sort((x, y) => y[1] - x[1]);
    const [dom, nDom] = ordem[0];
    const [fraco, nFraco] = ordem[ordem.length - 1];
    const g = Object.entries(extra.ganchos || {}).sort((x, y) => y[1] - x[1])[0];
    return [
      { rotulo: 'dominant angle', valor: `${nome(ANGULOS, dom)} (${nDom})` },
      { rotulo: 'opportunity: least used', valor: `${nome(ANGULOS, fraco)} (${nFraco})` },
      g ? { rotulo: 'most used hook', valor: nome(GANCHOS, g[0]) } : null,
    ].filter(Boolean);
  },

  dados: [
    { id: 'a1', marca: 'Grão Nobre', formato: 'Feed · Instagram', ativo: 'ativo há 64 dias', avatar: '☕', texto: 'Seu café da manhã termina em azia? O problema não é você, é o café torrado demais do supermercado. O Grão Nobre tem torra média e acidez equilibrada. Teste por 30 dias.', esperado: { angulo: 'dor', gancho: 'pergunta', agressividade: [0, 1] } },
    { id: 'a2', marca: 'Torra Viva', formato: 'Reels · Instagram', ativo: 'ativo há 38 dias', avatar: '🔥', texto: '38.412 assinantes já trocaram o café de mercado pelo Torra Viva. Nota 4,9 em 12 mil avaliações. Vem ver por que ninguém volta atrás.', esperado: { angulo: 'prova_social', gancho: 'numero', agressividade: [0, 1] } },
    { id: 'a3', marca: 'Moka Clube', formato: 'Stories', ativo: 'ativo há 2 dias', avatar: '🫘', texto: 'R$ 19,90 no primeiro mês, com caneca de brinde. É só até meia-noite de hoje: depois volta para R$ 59. CORRE!', esperado: { angulo: 'oferta_urgencia', gancho: 'numero', agressividade: [2, 3] } },
    { id: 'a4', marca: 'Café Serra Alta', formato: 'Feed · Facebook', ativo: 'ativo há 120 dias', avatar: '⛰️', texto: 'Quem escolhe o café que você bebe? Aqui é o Rafael Tavares, tricampeão brasileiro de barismo, que prova cada lote antes de ele ir para a sua casa.', esperado: { angulo: 'autoridade', gancho: 'pergunta', agressividade: [0, 1] } },
    { id: 'a5', marca: 'Fazenda Aurora', formato: 'Reels · Instagram', ativo: 'ativo há 22 dias', avatar: '🌅', texto: 'Acorde com cheiro de café de fazenda todos os dias. Grãos colhidos à mão, torrados na semana e entregues na sua porta. Seu ritual da manhã nunca mais vai ser o mesmo.', esperado: { angulo: 'desejo', gancho: 'promessa', agressividade: [0, 1] } },
    { id: 'a6', marca: 'Bendito Grão', formato: 'Feed · Instagram', ativo: 'ativo há 15 dias', avatar: '🙏', texto: 'Por que o café do hotel é sempre melhor que o seu? Não é a máquina. Descubra o detalhe que quase todo mundo erra em casa (e que custa zero).', esperado: { angulo: 'curiosidade', gancho: 'pergunta', agressividade: [0, 1] } },
    { id: 'a7', marca: 'Pó de Ouro Cafés', formato: 'Reels · Instagram', ativo: 'ativo há 9 dias', avatar: '🪙', texto: 'Café tradicional de supermercado é a pior coisa que você coloca no corpo de manhã. Tem casca, pau e grão podre moído junto. A gente mostrou tudo no vídeo.', esperado: { angulo: 'dor', gancho: 'polemica', agressividade: [2, 3] } },
    { id: 'a8', marca: 'Xícara Cheia', formato: 'Feed · Facebook', ativo: 'ativo há 47 dias', avatar: '🫖', texto: 'A dona Lúcia achava que café especial era frescura. Hoje ela não fica um dia sem. ⭐⭐⭐⭐⭐ "Melhor presente que meu filho me deu." — Lúcia, Belo Horizonte', esperado: { angulo: 'prova_social', gancho: 'historia', agressividade: [0, 1] } },
    { id: 'a9', marca: 'Barista em Casa', formato: 'Stories', ativo: 'ativo há 4 dias', avatar: '🏠', texto: 'Frete grátis para todo o Brasil neste fim de semana. Assine qualquer plano e ganhe um pacote extra de 250 g.', esperado: { angulo: 'oferta_urgencia', gancho: 'direto' } },
    { id: 'a10', marca: 'Cafeína Club', formato: 'Feed · Instagram', ativo: 'ativo há 73 dias', avatar: '⚡', texto: '15% OFF e frete grátis na primeira assinatura com o cupom CAFE15. Válido para os planos mensal e trimestral.', esperado: { angulo: 'oferta_urgencia', gancho: 'numero', agressividade: [0, 1] } },
    { id: 'a11', marca: 'Grão Nobre', formato: 'Reels · Instagram', ativo: 'ativo há 31 dias', avatar: '☕', texto: 'Domingo de manhã, a casa em silêncio e o cheiro do café subindo da prensa francesa. É esse momento que a gente entrega todo mês na sua porta.', esperado: { angulo: 'desejo', gancho: 'historia', agressividade: 0 } },
    { id: 'a12', marca: 'Moka Clube', formato: 'Carrossel · Instagram', ativo: 'ativo há 19 dias', avatar: '🫘', texto: '3 erros que estragam até o melhor café do mundo (o segundo quase todo mundo comete). Arrasta para o lado e confere.', esperado: { angulo: 'curiosidade', gancho: 'numero', agressividade: [0, 1] } },
    { id: 'a13', marca: 'Bendito Grão', formato: 'Reels · Instagram', ativo: 'ativo há 27 dias', avatar: '🙏', texto: 'Eu vivia jogando dinheiro fora com cápsula, e o café nem era bom. Pagava mais caro por um café pior. Troquei pelo Bendito Grão e hoje gasto a metade.', esperado: { angulo: ['dor', 'prova_social'], gancho: 'historia', agressividade: [0, 1] } },
    { id: 'a14', marca: 'Torra Viva', formato: 'Stories', ativo: 'ativo há 1 dia', avatar: '🔥', texto: 'Vai deixar passar? 40% OFF no plano anual só até domingo. Restam 112 assinaturas com esse preço.', esperado: { angulo: 'oferta_urgencia', gancho: 'pergunta', agressividade: [2, 3] } },
    { id: 'a15', marca: 'Fazenda Aurora', formato: 'Feed · Facebook', ativo: 'ativo há 210 dias', avatar: '🌅', texto: 'Meu bisavô plantou o primeiro pé de café desta fazenda com as próprias mãos. Hoje somos a única fazenda da região com certificação de origem e três prêmios nacionais de qualidade.', esperado: { angulo: 'autoridade', gancho: 'historia', agressividade: [0, 1] } },
    { id: 'a16', marca: 'Café Serra Alta', formato: 'Feed · Instagram', ativo: 'ativo há 56 dias', avatar: '⛰️', texto: 'Café Serra Alta: o café especial mais vendido do país em 2025. Mais de 50 mil pacotes por mês e 9 em cada 10 clientes renovam a assinatura.', esperado: { angulo: 'prova_social', gancho: 'direto', agressividade: [0, 1] } },
    { id: 'a17', marca: 'Xícara Cheia', formato: 'Reels · Instagram', ativo: 'ativo há 12 dias', avatar: '🫖', texto: 'Pare de lavar a sua cafeteira com detergente. O motivo vai te surpreender, e explica aquele gosto amargo que nunca sai.', esperado: { angulo: 'curiosidade', gancho: 'polemica' } },
    { id: 'a18', marca: 'Barista em Casa', formato: 'Feed · Instagram', ativo: 'ativo há 40 dias', avatar: '🏠', texto: 'Tome café de cafeteria premiada sem sair do sofá. Moído na hora certa para a sua cafeteira, com receita do barista em cada pacote.', esperado: { angulo: 'desejo', gancho: 'promessa', agressividade: [0, 1] } },
    { id: 'a19', marca: 'Pó de Ouro Cafés', formato: 'Stories', ativo: 'ativo há 1 dia', avatar: '🪙', texto: 'ÚLTIMA CHAMADA: 50% de desconto acaba hoje às 23h59. Depois disso, NUNCA MAIS esse preço. Clique agora!!!', esperado: { angulo: 'oferta_urgencia', gancho: 'direto', agressividade: [2, 3] } },
    { id: 'a20', marca: 'Moka Clube', formato: 'Feed · Facebook', ativo: 'ativo há 6 dias', avatar: '🫘', texto: 'Estamos contratando! Vagas para barista e atendente na nova loja do Centro de Curitiba. Mande seu currículo pelo link.', esperado: { angulo: 'outro', gancho: 'direto', agressividade: 0 } },
    { id: 'a21', marca: 'Torra Viva', formato: 'Feed · Instagram', ativo: 'ativo há 8 dias', avatar: '🔥', texto: 'Já provou o café que mais de 20 mil clientes aprovam? Só hoje ele está com 30% de desconto. Veja as avaliações e garanta o seu.', esperado: { angulo: ['prova_social', 'oferta_urgencia'], gancho: 'pergunta' } },
    { id: 'a22', marca: 'Fazenda Aurora', formato: 'Reels · Instagram', ativo: 'ativo há 33 dias', avatar: '🌅', texto: 'Aprovado por três baristas campeões e por mais de 15 mil clientes. Prove e tire a sua conclusão.', esperado: { angulo: ['prova_social', 'autoridade'], gancho: 'direto' } },
  ],
};
