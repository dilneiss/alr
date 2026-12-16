// News Radar — every AI headline falls into one of four levels; only must-see, fresh news becomes an alert.
// To adapt: change the audience and companies it follows, level descriptions, and sample headlines.

const CORTE_ALERTA = 0.5; // Confidence threshold for an alert (the live radar uses 0.15 to avoid missing a scoop).
const p = (a, k) => (a && a.probabilities ? a.probabilities[k] || 0 : 0);
const alerta = (resp) => p(resp.nivel, 'imperdivel') >= CORTE_ALERTA && !(resp.requentada && resp.requentada.noul >= 0.6);

export default {
  id: 'radar-noticias',
  titulo: 'News Radar',
  emoji: '📡',
  categoria: 'radares',
  ordem: 74,
  resumo: 'Hundreds of AI headlines per hour fall into 4 levels, and only the must-see that is actually new becomes a WhatsApp alert.',
  descricao: 'Jev classifies each headline on a four-level scale (noise, niche, good post, must-see) and detects recycled news. The alert rule is in the code and uses Jev’s confidence. This demo mirrors the live radar (AUC 0.958 across 259 labeled headlines).',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#ff6b35', acento2: '#ffd166' },
  origem: 'jev-news-radar: live since Oct 2, 2026; 37 sources; four-level scale (AUC 0.958)',

  contexto: {
    publico: 'A Brazilian AI creator who wants to be first to post what matters and ignore the rest.',
    empresas_grandes: 'In this demo, the four largest AI labs are fictional: Lumen AI (Lumen models and Lumi assistant), Nexo Labs (Nexo models), Órbita (Órbita search and assistant), and Prisma (social media and Prisma AI). A new model from any of them is a frontier release.',
    hoje: 'Tuesday, October 20, 2026',
  },

  decisoes: [
    {
      id: 'nivel', tipo: 'choice', titulo: 'News level',
      pergunta: 'Which level fits this headline for the creator in the context? Noise = not hard news; niche = hard news but small; good post = a major company’s relevant release or event; must-see = a new model from one of the four major labs or a major feature released to all users of a leading assistant, something everyone in AI will discuss today.',
      opcoes: [
        { id: 'imperdivel', rotulo: 'Must-see', icone: '🚨', cor: '#ef4444', desc: 'a new model from Lumen AI, Nexo Labs, Órbita, or Prisma; a major feature released to all Lumi, Órbita, or Prisma AI users; or an event everyone in AI will discuss today' },
        { id: 'bom_post', rotulo: 'Good post', icone: '📸', cor: '#f59e0b', desc: 'a major AI or technology company release or event the audience would want to see today' },
        { id: 'nicho', rotulo: 'Niche', icone: '🔎', cor: '#60a5fa', desc: 'hard but small news: a startup or niche company, minor feature, behind-the-scenes investment, or regional or academic topic' },
        { id: 'ruido', rotulo: 'Noise', icone: '💤', cor: '#64748b', desc: 'not hard news: opinion, analysis, tutorial, list, review, rumor, stock movement, or retrospective' },
      ],
    },
    {
      id: 'requentada', tipo: 'noul', titulo: 'Recycled', rotulo: 'recycled news', icone: '♨️', tom: 'medio', limiar: 0.6,
      pergunta: 'Does the headline clearly revisit an announcement or release from ANOTHER DAY (for example, “a week later,” “remember,” “one month after launch,” or “what has changed since”)? A tutorial, opinion, list, review with no time reference, or today’s news is not recycled.',
    },
  ],

  fluxo: {
    colunas: 'nivel',
    rotuloItem: 'Headline',
    lote: 4,
    ritmo: 3800,
    cartao: { titulo: 'manchete', subtitulo: 'veiculo', meta: 'hora', avatar: 'avatar' },
    entrada: { placeholder: 'Paste an AI headline to see which level it falls into…', botao: 'Classify' },
    rotuloFila: 'Incoming headlines',
    rotuloFeitos: 'headlines',
  },
  textoItem: (it) => `${it.manchete} (${it.veiculo})`,

  // The code triggers alerts when must-see confidence clears the threshold and the story is not recycled.
  cartaoExtra(item, resp) {
    if (alerta(resp)) return `<span class="mj-chip ruim" title="Must-see confidence = ${Math.round(p(resp.nivel, 'imperdivel') * 100)}%: the code sends an alert">📲 WhatsApp alert</span>`;
    return '';
  },
  aoDecidir(item, resp, extra) {
    if (!resp.nivel) return;
    extra.total = (extra.total || 0) + 1;
    if (alerta(resp)) extra.alertas = (extra.alertas || 0) + 1;
    if (resp.nivel.choice === 'ruido') extra.ruido = (extra.ruido || 0) + 1;
    if (resp.requentada && resp.requentada.noul >= 0.6) extra.requentadas = (extra.requentadas || 0) + 1;
  },
  resumoExtra(extra) {
    if (!extra.total) return [];
    return [
      { rotulo: 'WhatsApp alerts', valor: String(extra.alertas || 0) },
      { rotulo: 'noise ignored', valor: `${extra.ruido || 0} of ${extra.total}` },
      { rotulo: 'recycled stories blocked', valor: String(extra.requentadas || 0) },
    ];
  },

  dados: [
    { id: 'n1', avatar: '🛰️', hora: '08:02', veiculo: 'Portal Byte', manchete: 'Lumen AI lança o Lumen 5, novo modelo que supera o anterior em todos os testes de raciocínio', esperado: { nivel: 'imperdivel', requentada: false } },
    { id: 'n2', avatar: '📝', hora: '08:05', veiculo: 'Blog do Dev', manchete: '10 prompts para escrever e-mails melhores com IA', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n3', avatar: '🗞️', hora: '08:09', veiculo: 'Agência Sinal', manchete: 'Startup gaúcha VozFácil lança transcrição com IA para cartórios', esperado: { nivel: 'nicho', requentada: false } },
    { id: 'n4', avatar: '💼', hora: '08:14', veiculo: 'Circuito Online', manchete: 'Nexo Labs anuncia versão do Nexo para empresas, com controles de privacidade e de administração', esperado: { nivel: 'bom_post', requentada: false } },
    { id: 'n5', avatar: '🔬', hora: '08:20', veiculo: 'Radar Tech', manchete: 'Uma semana depois, o que mudou com o Lumen 5? Fizemos 30 testes', esperado: { nivel: 'ruido', requentada: true } },
    { id: 'n6', avatar: '📈', hora: '08:26', veiculo: 'Mercado em Bits', manchete: 'Ações da Prisma sobem 4% depois do balanço trimestral', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n7', avatar: '🎙️', hora: '08:31', veiculo: 'Portal Byte', manchete: 'Assistente Órbita ganha modo de voz em tempo real em português para todos os usuários, inclusive no plano grátis', esperado: { nivel: 'imperdivel', requentada: false } },
    { id: 'n8', avatar: '🕶️', hora: '08:37', veiculo: 'The Prompt Post', manchete: 'Prisma lança óculos com assistente de IA que traduz conversas em tempo real', esperado: { nivel: ['bom_post', 'imperdivel'], requentada: false } },
    { id: 'n9', avatar: '🤫', hora: '08:44', veiculo: 'Circuito Online', manchete: 'Rumor: Lumen AI pode lançar navegador próprio ainda este ano', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n10', avatar: '🏥', hora: '08:50', veiculo: 'Diário Digital do Sul', manchete: 'Prefeitura de Vale Verde testa chatbot para agendar consultas nos postos de saúde', esperado: { nivel: 'nicho', requentada: false } },
    { id: 'n11', avatar: '💬', hora: '08:55', veiculo: 'Radar Tech', manchete: 'Opinião: a IA não vai tirar o seu emprego, vai mudar o seu emprego', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n12', avatar: '📱', hora: '09:01', veiculo: 'Agência Sinal', manchete: 'Nexo Labs lança o Nexo 4, modelo aberto que roda no celular e empata com os maiores modelos fechados', esperado: { nivel: 'imperdivel', requentada: false } },
    { id: 'n13', avatar: '⏪', hora: '09:08', veiculo: 'Blog do Dev', manchete: 'Relembre: tudo o que a Órbita anunciou no evento de setembro', esperado: { nivel: 'ruido', requentada: true } },
    { id: 'n14', avatar: '💰', hora: '09:13', veiculo: 'Mercado em Bits', manchete: 'Fundo compra participação minoritária em startup de dados de Recife', esperado: { nivel: 'nicho', requentada: false } },
    { id: 'n15', avatar: '🧠', hora: '09:19', veiculo: 'The Prompt Post', manchete: 'Lumi, o assistente da Lumen AI, passa a lembrar das conversas anteriores para todos os usuários', esperado: { nivel: ['imperdivel', 'bom_post'], requentada: false } },
    { id: 'n16', avatar: '💻', hora: '09:24', veiculo: 'Portal Byte', manchete: 'Review: testamos o novo notebook com chip de IA da Kronos', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n17', avatar: '📊', hora: '09:30', veiculo: 'Circuito Online', manchete: 'Um mês depois do lançamento, Nexo 3 chega a 10 milhões de downloads', esperado: { requentada: true } },
    { id: 'n18', avatar: '🌱', hora: '09:36', veiculo: 'Agência Sinal', manchete: 'Pesquisadores de universidade mineira criam IA que identifica pragas na soja pela foto', esperado: { nivel: 'nicho', requentada: false } },
    { id: 'n19', avatar: '🤝', hora: '09:41', veiculo: 'Radar Tech', manchete: 'Lumen AI e Prisma fecham acordo de US$ 2 bilhões para a Lumen usar os chips de IA da Prisma', esperado: { nivel: ['bom_post', 'imperdivel'], requentada: false } },
    { id: 'n20', avatar: '🗓️', hora: '09:47', veiculo: 'Blog do Dev', manchete: 'Como usar o Lumi para planejar a sua semana: passo a passo', esperado: { nivel: 'ruido', requentada: false } },
    { id: 'n21', avatar: '📋', hora: '09:52', veiculo: 'Diário Digital do Sul', manchete: 'Órbita adiciona atalho de IA no app de planilhas para resumir tabelas', esperado: { nivel: ['nicho', 'bom_post'], requentada: false } },
    { id: 'n22', avatar: '🎓', hora: '09:58', veiculo: 'The Prompt Post', manchete: 'Prisma AI passa a gerar vídeos de até 1 minuto a partir de uma foto, para todos os usuários do app', esperado: { nivel: ['imperdivel', 'bom_post'], requentada: false } },
  ],
};
