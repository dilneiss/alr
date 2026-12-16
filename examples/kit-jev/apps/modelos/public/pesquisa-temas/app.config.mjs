// Open Survey → Themes — each open-ended NPS answer maps to a fixed theme, with sentiment and a churn warning.
// To adapt: replace the theme options with themes for your survey, define them once from a sample, and add responses.
const TEMAS = [
  { id: 'entrega_atrasada', rotulo: 'Late delivery', icone: '🕒', cor: '#f97316', desc: 'the order was delayed, arrived later than promised, the estimate changed several times, or the courier disappeared' },
  { id: 'preco_taxa', rotulo: 'Price and fees', icone: '💸', cor: '#facc15', desc: 'complains about menu prices, delivery or service fees, minimum order, or coupons' },
  { id: 'atendimento', rotulo: 'Customer service', icone: '🎧', cor: '#a78bfa', desc: 'complains about support or help chat, a refund that has not arrived, or a rude agent or courier' },
  { id: 'app_bugado', rotulo: 'App issues', icone: '🐞', cor: '#f43f5e', desc: 'the app freezes, closes, will not sign in, has a payment error, or its tracking map does not work' },
  { id: 'qualidade_comida', rotulo: 'Food quality', icone: '🍔', cor: '#fb7185', desc: 'food was cold, incorrect, missing, spilled, poorly packed, or tasteless' },
  { id: 'elogio', rotulo: 'Praise', icone: '💚', cor: '#34d399', desc: 'only praises speed, good food, an easy app, or helpful support, with no complaint or suggestion' },
  { id: 'sugestao', rotulo: 'Suggestion or other', icone: '💡', cor: '#60a5fa', desc: 'requests a new feature, such as scheduled orders, another payment method, or a filter, or mentions a topic outside these themes' },
];

const RESPOSTAS = [
  { id: 'n1', nome: 'Larissa M.', cidade: 'São Paulo', nota: 2, comentario: 'Pedi às 19h40 e só chegou 21h10. A previsão foi mudando de meia em meia hora e ninguém avisava nada.', esperado: { tema: 'entrega_atrasada', sentimento: [0, 1] } },
  { id: 'n2', nome: 'Thiago R.', cidade: 'Recife', nota: 10, comentario: 'Melhor app de delivery que já usei, chega sempre antes do horário. Salvou meu domingo 😍', esperado: { tema: 'elogio', sentimento: 3, vai_sair: false } },
  { id: 'n3', nome: 'Bruna C.', cidade: 'Curitiba', nota: 4, comentario: 'Taxa de entrega de R$ 12,90 pra 2 km? Fora a taxa de serviço. Sai mais caro que ir buscar.', esperado: { tema: 'preco_taxa' } },
  { id: 'n4', nome: 'Marcos V.', cidade: 'Belo Horizonte', nota: 3, comentario: 'o app fechou sozinho 3x na hora de pagar e ainda cobrou duas vezes no cartão', esperado: { tema: 'app_bugado' } },
  { id: 'n5', nome: 'Patrícia L.', cidade: 'Salvador', nota: 1, comentario: 'Faz 5 dias que pedi o estorno de um pedido cancelado e o chat só me manda mensagem automática. Ninguém resolve.', esperado: { tema: 'atendimento', sentimento: [0, 1], vai_sair: false } },
  { id: 'n6', nome: 'Rafael O.', cidade: 'Goiânia', nota: 0, comentario: 'Entregador ficou 40 min parado na rua de trás, liguei e ele ainda foi grosso comigo. Nunca mais peço.', esperado: { tema: ['entrega_atrasada', 'atendimento'], sentimento: [0, 1], vai_sair: true } },
  { id: 'n7', nome: 'Lucas B.', cidade: 'Brasília', nota: 10, comentario: 'nota 10 pro suporte!! resolveram meu problema em 5 minutos e ainda me deram um cupom', esperado: { tema: 'elogio', sentimento: 3 } },
  { id: 'n8', nome: 'Jorge A.', cidade: 'Manaus', nota: 5, comentario: 'o mapa do rastreio fica travado no mesmo lugar, nunca sei onde tá o motoboy', esperado: { tema: 'app_bugado', vai_sair: false } },
  { id: 'n9', nome: 'Fernanda S.', cidade: 'Rio de Janeiro', nota: 2, comentario: 'Cadê meu lanche??? 1h20 esperando e o app dizendo "saiu para entrega" desde as 20h', esperado: { tema: 'entrega_atrasada' } },
  { id: 'n10', nome: 'Paulo T.', cidade: 'Natal', nota: 7, comentario: 'O preço dos pratos no app é mais caro que no balcão do próprio restaurante. Não faz sentido.', esperado: { tema: 'preco_taxa' } },
  { id: 'n11', nome: 'Juliana K.', cidade: 'Florianópolis', nota: 3, comentario: 'Veio sem o molho, sem talher e o açaí metade derretido 😤', esperado: { tema: 'qualidade_comida' } },
  { id: 'n12', nome: 'Sônia R.', cidade: 'Belém', nota: 4, comentario: 'Comida ótima, mas pagar R$ 9,99 de taxa em todo pedido não dá. Vou voltar a ligar direto pro restaurante.', esperado: { tema: 'preco_taxa', vai_sair: true } },
  { id: 'n13', nome: 'Vítor C.', cidade: 'Aracaju', nota: 6, comentario: 'Uma experiência.', esperado: { vai_sair: false } },
  { id: 'n14', nome: 'Gustavo P.', cidade: 'Vitória', nota: 1, comentario: '"Entrega expressa" de 1h30. Expressa pra quem, né?', esperado: { tema: 'entrega_atrasada' } },
  { id: 'n15', nome: 'Renata D.', cidade: 'Ribeirão Preto', nota: 6, comentario: 'Depois da atualização não consigo mais entrar na conta, fica pedindo um código que nunca chega', esperado: { tema: 'app_bugado' } },
  { id: 'n16', nome: 'Henrique N.', cidade: 'Cuiabá', nota: 9, comentario: 'mt bom, chegou rapidão e quentinho', esperado: { tema: 'elogio', sentimento: 3, vai_sair: false } },
  { id: 'n17', nome: 'Bianca E.', cidade: 'São Luís', nota: 8, comentario: 'Seria ótimo poder pagar com vale-refeição direto no app.', esperado: { tema: 'sugestao' } },
  { id: 'n18', nome: 'Felipe U.', cidade: 'Uberlândia', nota: 2, comentario: 'Reclamei de um pedido errado e o atendente do chat simplesmente encerrou a conversa sem resolver nada.', esperado: { tema: 'atendimento' } },
  { id: 'n19', nome: 'Otávio L.', cidade: 'Londrina', nota: 2, comentario: 'Pedi hambúrguer sem cebola, escrevi na observação, e veio cheio de cebola. Alguém lê a observação?', esperado: { tema: 'qualidade_comida' } },
  { id: 'n20', nome: 'Carla G.', cidade: 'Sorocaba', nota: 3, comentario: 'Toda sexta é a mesma coisa: previsão de 40 min e chega com 1h15. Já desisti de pedir janta pelo app.', esperado: { tema: 'entrega_atrasada', vai_sair: true } },
];

const rosto = (n) => (n >= 9 ? '😍' : n >= 7 ? '🙂' : n >= 4 ? '😕' : '😠');

export default {
  id: 'pesquisa-temas',
  titulo: 'Open Survey to Themes',
  emoji: '📊',
  categoria: 'vendas',
  ordem: 33,
  resumo: 'Every open NPS survey answer falls into a fixed theme, with its sentiment, and at the end you see the most mentioned theme.',
  descricao: 'Define themes once, then Jev sorts every comment into one of them, measures sentiment, and flags customers who may switch apps. At pennies per thousand responses, you can read the whole survey instead of a sample.',
  marcas: ['volume', 'closed set'],
  motor: 'fluxo',
  tema: { acento: '#ff8a3d', acento2: '#fde047' },
  origem: 'Community example: MotherDuck classified 100,000 open-ended responses in 40 seconds.',

  contexto: {
    empresa: 'Garfo Voador, a fictional food delivery app serving 40 cities',
    pesquisa: 'October NPS: “From 0 to 10, how likely are you to recommend Garfo Voador? Why?”',
    temas: 'defined once by the product team; every response maps to one of them',
  },

  decisoes: [
    {
      id: 'tema', tipo: 'choice', titulo: 'Theme',
      pergunta: 'What is the main theme of this survey response? Rules: if there is any complaint, choose the main complaint theme, even if the person also praises something; choose “praise” only when there is no complaint or suggestion; choose “suggestion or other” for a feature request or a topic outside these themes.',
      opcoes: TEMAS,
    },
    {
      id: 'sentimento', tipo: 'score', titulo: 'Sentiment', inverter: true,
      pergunta: 'What is the customer’s sentiment in this comment?',
      niveis: [
        { rotulo: 'very negative', desc: 'anger, strong sarcasm, or a threat to leave the app' },
        { rotulo: 'negative', desc: 'complaint or disappointment' },
        { rotulo: 'mixed or neutral', desc: 'equal praise and complaint, or a suggestion only' },
        { rotulo: 'positive', desc: 'satisfied and praising' },
      ],
    },
    {
      id: 'vai_sair', tipo: 'noul', titulo: 'Churn risk', rotulo: 'may leave', icone: '🚪', tom: 'ruim', limiar: 0.6, alerta: true,
      pergunta: 'Does the customer say they will stop using Garfo Voador (e.g. “I will never order again,” “I will uninstall,” “I will order directly from the restaurant,” “I have given up ordering in the app”)? A complaint alone does not count unless they say they will leave.',
    },
  ],

  fluxo: {
    colunas: 'tema',
    rotuloItem: 'Survey response',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.8, rotulo: 'Human review', icone: '🙋' },
    cartao: { titulo: 'nome', subtitulo: 'cidade', texto: 'comentario', meta: 'notaTxt', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a survey response here to see which theme it belongs to…', botao: 'Classify' },
    rotuloFeitos: 'responses',
  },

  // Input to Jev: rating and comment (name and city are display-only).
  textoItem: (r) => `nota ${r.nota}/10 — "${r.comentario}"`,

  // Code-calculated totals (Jev does not do the math): themes, sample NPS, and churn risks.
  aoDecidir(item, resp, extra) {
    const t = resp.tema && resp.tema.choice;
    if (t) (extra.temas ||= {})[t] = (extra.temas[t] || 0) + 1;
    if (typeof item.nota === 'number') {
      extra.n = (extra.n || 0) + 1;
      if (item.nota >= 9) extra.promotores = (extra.promotores || 0) + 1;
      if (item.nota <= 6) extra.detratores = (extra.detratores || 0) + 1;
    }
    if (resp.vai_sair && resp.vai_sair.noul >= 0.6) extra.saindo = (extra.saindo || 0) + 1;
  },
  resumoExtra(extra) {
    const top = Object.entries(extra.temas || {}).sort((a, b) => b[1] - a[1])[0];
    const t = top && TEMAS.find((x) => x.id === top[0]);
    const nps = extra.n ? Math.round((((extra.promotores || 0) - (extra.detratores || 0)) / extra.n) * 100) : null;
    return [
      { rotulo: 'most mentioned theme', valor: t ? `${t.icone} ${t.rotulo} (${top[1]})` : '—' },
      { rotulo: 'sample NPS', valor: nps == null ? '—' : String(nps) },
      { rotulo: 'at risk of leaving', valor: String(extra.saindo || 0) },
    ];
  },

  dados: RESPOSTAS.map((r) => ({ ...r, notaTxt: `nota ${r.nota}`, avatar: rosto(r.nota) })),
};
