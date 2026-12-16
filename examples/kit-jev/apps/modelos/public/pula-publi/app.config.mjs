// YouTube Ad Skipper — reads the transcript section by section, labels ads, self-promotion, intros, and outros, and totals the skippable time.
// To adapt: paste the video transcript as timed segments and update the channel context.
const TRECHOS = [
  { id: 't1', inicio: 0, fim: 20, fala: '[vinheta] Fala, galera! Bem-vindos de volta ao Teste Sincero.', esperado: { tipo: 'abertura_encerramento', pular: true } },
  { id: 't2', inicio: 20, fim: 55, fala: 'Hoje eu passei 30 dias com o Sonora Air, um fone de R$ 199, pra ver se ele encara um de R$ 1.000. Spoiler: em uma coisa ele ganha.', esperado: { tipo: ['abertura_encerramento', 'conteudo'] } },
  { id: 't3', inicio: 55, fim: 110, fala: 'Mas antes, esse vídeo é patrocinado pelo Banco Trevo. Abrindo a conta pelo link da descrição você ganha 3 meses sem tarifa e cartão sem anuidade.', esperado: { tipo: 'publi', pular: true } },
  { id: 't4', inicio: 110, fim: 150, fala: 'E o app do Trevo separa os seus gastos por categoria sozinho. Link na descrição, cupom TESTE10. Valeu, Trevo!', esperado: { tipo: 'publi', pular: true } },
  { id: 't5', inicio: 150, fim: 230, fala: 'Bom, vamos ao fone. A caixa vem com três tamanhos de borracha, cabo USB-C e só. O estojo é fosco e não risca fácil, gostei.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't6', inicio: 230, fim: 310, fala: 'Bateria: medi com música no volume 60%. Deu 7 horas e 40 minutos no fone e mais umas três cargas no estojo.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't7', inicio: 310, fim: 345, fala: 'Se você tá curtindo, deixa o like e se inscreve, que isso ajuda demais o canal a crescer.', esperado: { tipo: 'autopromocao', pular: true } },
  { id: 't8', inicio: 345, fim: 420, fala: 'Som: o grave é forte, até demais em alguns estilos. Em podcast a voz fica um pouco abafada.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't9', inicio: 420, fim: 470, fala: 'Aliás, eu montei uma planilha com todos os fones que testei esse ano. Tá no meu Instagram, @testesincero, passa lá.', esperado: { tipo: 'autopromocao' } },
  { id: 't10', inicio: 470, fim: 540, fala: 'Chamada de vídeo: testei na rua com vento e do outro lado ouviram bem, mas o barulho do ônibus passou inteiro.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't11', inicio: 540, fim: 590, fala: 'E falando em barulho: sabe aquele barulhinho bom do dinheiro rendendo? No Trevo, o saldo rende 110% do CDI desde o primeiro dia. Link aí embaixo.', esperado: { tipo: 'publi', pular: true } },
  { id: 't12', inicio: 590, fim: 660, fala: 'Cancelamento de ruído: não espere milagre. Tira o zumbido do ar-condicionado, mas voz de gente passa.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't13', inicio: 660, fim: 720, fala: 'Pontos negativos: o app do fone trava às vezes e não tem equalizador. Pelo preço, dá pra perdoar.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't14', inicio: 720, fim: 760, fala: '[música de fundo] … opa, a câmera desligou, perai … pronto, voltei.', esperado: { tipo: 'outro', pular: true } },
  { id: 't15', inicio: 760, fim: 820, fala: 'Veredito: pra academia e ônibus, vale cada centavo. Pra quem passa o dia em chamada, eu pagaria mais.', esperado: { tipo: 'conteudo', pular: false } },
  { id: 't16', inicio: 820, fim: 855, fala: 'E se você quer aprender a editar vídeo do jeito que eu edito, meu curso Edição Sincera tá com 30% de desconto essa semana.', esperado: { tipo: 'autopromocao', pular: true } },
  { id: 't17', inicio: 855, fim: 880, fala: 'É isso, galera! Obrigado por assistir e até o próximo vídeo.', esperado: { tipo: 'abertura_encerramento', pular: true } },
  { id: 't18', inicio: 880, fim: 900, fala: '[tela final] Assista também: "Os 5 piores fones de 2026"', esperado: { tipo: ['autopromocao', 'abertura_encerramento'], pular: true } },
];

const mmss = (s) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`;

export default {
  id: 'pula-publi',
  titulo: 'YouTube Ad Skipper',
  emoji: '⏭️',
  categoria: 'vendas',
  ordem: 39,
  resumo: 'It reads the video transcript section by section and marks on the timeline the ad, the self-promo, the intro and the outro, with the time you can skip.',
  descricao: 'Talking about the product being reviewed is content; talking about the sponsoring bank is an ad, even when it appears mid-sentence (“speaking of noise…”). Jev separates them by segment, stars mark ads, and the code totals how much time can be skipped.',
  marcas: ['volume', 'closed list'],
  motor: 'fluxo',
  tema: { acento: '#8fd400', acento2: '#22d3ee' },

  contexto: {
    canal: 'Teste Sincero — canal de reviews de tecnologia (fictício)',
    video: '“Is the R$ 199 earbud worth it? I tested it for 30 days”: a 15-minute review of the Sonora Air',
    quem_usa: 'someone who wants to watch only the main content and skip the rest',
  },

  decisoes: [
    {
      id: 'tipo', tipo: 'choice', titulo: 'Segment type',
      pergunta: 'What kind of segment is this? Rules: paid sponsor promotion (coupon, sponsor link, “sponsored by,” or benefits of the sponsor’s product) → ad, even when it interrupts a sentence about the topic; creator promoting themself (like, subscribe, social media, another video, course, or store) → self-promotion; intro music, greeting, or goodbye → intro/outro; discussing the product being reviewed is content, not an ad.',
      opcoes: [
        { id: 'conteudo', rotulo: 'Content', icone: '🎬', cor: '#22d3ee', desc: 'the video topic: test, explanation, opinion, pros and cons of the reviewed product, or verdict' },
        { id: 'publi', rotulo: 'Ad', icone: '💰', cor: '#f43f5e', desc: 'paid promotion from a sponsor: “sponsored by,” coupon, sponsor link, or sponsor-product benefits' },
        { id: 'autopromocao', rotulo: 'Self-promotion', icone: '📣', cor: '#f59e0b', desc: 'the creator promoting their own channel or business: likes, subscriptions, Instagram, another video, course, or store' },
        { id: 'abertura_encerramento', rotulo: 'Intro / outro', icone: '👋', cor: '#a78bfa', desc: 'intro music, welcome, goodbye, or “see you in the next video”' },
        { id: 'outro', rotulo: 'No useful speech', icone: '⏸️', cor: '#64748b', desc: 'music, silence, recording error, or clipped speech with no content' },
      ],
    },
    {
      id: 'pular', tipo: 'noul', titulo: 'Can skip', rotulo: 'skip', icone: '⏭️', tom: 'acento', limiar: 0.6,
      pergunta: 'Can someone who only wants the main topic skip this segment without missing any content (a test, opinion, tip, or verdict about the reviewed product)?',
    },
  ],

  fluxo: {
    layout: 'linha',
    colunas: 'tipo',
    rotuloItem: 'Transcript segment',
    lote: 4,
    ritmo: 5500,
    linha: { titulo: 'Video timeline (★ = ad)', inicio: 'inicio', fim: 'fim', duracao: 900, estrela: { decisao: 'tipo', opcoes: ['publi'], alerta: true } },
    cartao: { titulo: 'tempo', texto: 'fala' },
    entrada: { placeholder: 'Paste a video segment transcript to see whether it is an ad…', botao: 'Review segment' },
    rotuloFeitos: 'segments',
  },

  // Jev receives the segment position (useful for intros and outros) and the transcript.
  textoItem: (t) => `[${t.tempo} de 15:00] ${t.fala}`,

  // The code totals each segment's duration by type.
  aoDecidir(item, resp, extra) {
    if (typeof item.inicio !== 'number') return;
    const dur = item.fim - item.inicio;
    extra.total = (extra.total || 0) + dur;
    if (resp.tipo && resp.tipo.choice === 'publi') extra.publi = (extra.publi || 0) + dur;
    if (resp.pular && resp.pular.noul >= 0.6) extra.pulavel = (extra.pulavel || 0) + dur;
  },
  resumoExtra: (extra) => [
    { rotulo: 'publi', valor: mmss(extra.publi || 0) },
    { rotulo: 'skippable time', valor: `${mmss(extra.pulavel || 0)} (${extra.total ? Math.round(((extra.pulavel || 0) / extra.total) * 100) : 0}%)` },
  ],

  dados: TRECHOS.map((t) => ({ ...t, tempo: `${mmss(t.inicio)}–${mmss(t.fim)}` })),
};
