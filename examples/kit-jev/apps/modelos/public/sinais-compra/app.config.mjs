// Buying Signal Radar — posts, job openings and news from target companies become strong, medium or no signals; alert the salesperson when appropriate.
// To adapt: replace what you sell and your ideal customer (context), signal types and sample posts.

const LIMIAR_AVISO = 0.75; // Alert the salesperson when the probability of a strong signal reaches this threshold.

export default {
  id: 'sinais-compra',
  titulo: 'Buying Signal Radar',
  emoji: '🎯',
  categoria: 'radares',
  ordem: 78,
  resumo: 'Posts, job openings and news from target companies become a strong, medium or no signal, and the salesperson is only called when it is worth it.',
  descricao: 'Jev reads each post, job opening or news item from a target company and classifies the buying signal by strength and type (hiring, funding, expansion, competitor complaint, leadership change…). Code alerts the salesperson only when a strong signal clears the threshold.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#2ec27e', acento2: '#f6d32d' },
  origem: 'IDEAS-100-APPS #78 — hiring for X? raised money? unhappy with a competitor? → alert the salesperson',

  contexto: {
    o_que_vendemos: 'We are Atende+ (fictional): customer support automation with an AI chatbot for WhatsApp and websites, message triage and a support team dashboard.',
    cliente_ideal: 'Companies with 50 to 500 employees and high customer contact: retail, healthcare, education and services',
  },

  decisoes: [
    {
      id: 'forca', tipo: 'choice', titulo: 'Signal strength',
      pergunta: 'For a company selling customer support automation (context), how strong is the buying signal in this post, job opening or news item? Strong = an immediate support pain or a change likely to lead to a purchase within weeks; medium = a change that could lead to a purchase in months; no signal = unrelated to support or buying.',
      opcoes: [
        { id: 'sinal_forte', rotulo: 'Strong signal', icone: '🔥', cor: '#84cc16', desc: 'hiring many support agents or building a support center; complaints about current support or tools; new customer experience or support leadership; major expansion that will multiply customers' },
        { id: 'sinal_medio', rotulo: 'Medium signal', icone: '🌤️', cor: '#fbbf24', desc: 'raised funding, small expansion, hiring for technology or marketing, or a leadership change outside support' },
        { id: 'sem_sinal', rotulo: 'No signal', icone: '💤', cor: '#64748b', desc: 'award, holiday, motivational or corporate post, job unrelated to support, or a company outside the target profile' },
      ],
    },
    {
      id: 'tipo_sinal', tipo: 'choice', titulo: 'Signal type',
      pergunta: 'What type of event does this post, job opening or news item show?',
      opcoes: [
        { id: 'contratando', rotulo: 'hiring', icone: '🧑‍💼', desc: 'an open role or hiring announcement' },
        { id: 'captou_investimento', rotulo: 'raised funding', icone: '💰', desc: 'received funding, an investment round or a major loan' },
        { id: 'expansao', rotulo: 'expansion', icone: '📍', desc: 'opened or plans to open stores, locations, cities or a new product line' },
        { id: 'dor_no_atendimento', rotulo: 'support pain', icone: '😩', desc: 'the company complains about its support: queues, message volume, delays or an overloaded team' },
        { id: 'reclamou_de_concorrente', rotulo: 'competitor complaint', icone: '🗯️', desc: 'complains about its current support tool or provider, or is looking for an alternative' },
        { id: 'troca_de_lideranca', rotulo: 'leadership change', icone: '🔄', desc: 'a new director, manager or executive joined' },
        { id: 'nenhum', rotulo: 'none', icone: '•', esconderChip: true, desc: 'none of these events (award, holiday, motivational post or unrelated product news)' },
      ],
    },
  ],

  fluxo: {
    colunas: 'forca',
    rotuloItem: 'Post',
    lote: 4,
    ritmo: 3800,
    cartao: { titulo: 'empresa', subtitulo: 'fonte', texto: 'texto', meta: 'quando', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a post, job opening or news item from a target company to see the signal strength…', botao: 'Assess signal' },
    rotuloFila: 'Posts from target companies',
    rotuloFeitos: 'posts',
  },
  textoItem: (it) => `${it.empresa} (${it.fonte}): ${it.texto}`,

  // Code alerts the salesperson only for a strong signal above the threshold.
  cartaoExtra(item, resp) {
    const pf = resp.forca && resp.forca.probabilities ? resp.forca.probabilities.sinal_forte || 0 : 0;
    return pf >= LIMIAR_AVISO ? `<span class="mj-chip bom" title="P(strong signal) = ${Math.round(pf * 100)}%">📣 alert the salesperson</span>` : '';
  },
  aoDecidir(item, resp, extra) {
    if (!resp.forca) return;
    extra.total = (extra.total || 0) + 1;
    const pf = resp.forca.probabilities ? resp.forca.probabilities.sinal_forte || 0 : 0;
    if (pf >= LIMIAR_AVISO) extra.avisos = (extra.avisos || 0) + 1;
    if (resp.forca.choice === 'sem_sinal') extra.ruido = (extra.ruido || 0) + 1;
  },
  resumoExtra(extra) {
    if (!extra.total) return [];
    return [
      { rotulo: 'salesperson alerts', valor: `${extra.avisos || 0} of ${extra.total}` },
      { rotulo: 'noise ignored', valor: String(extra.ruido || 0) },
    ];
  },

  dados: [
    { id: 's1', avatar: '💊', empresa: 'Rede Farmácia Bem Estar', fonte: 'vaga no LinkedIn', quando: 'há 5 min', texto: 'Estamos contratando 25 atendentes para a nossa nova central de atendimento ao cliente, em Recife.', esperado: { forca: 'sinal_forte', tipo_sinal: 'contratando' } },
    { id: 's2', avatar: '🏫', empresa: 'Escola Horizonte', fonte: 'notícia', quando: 'há 12 min', texto: 'A Escola Horizonte recebeu um aporte de R$ 20 milhões e planeja abrir 6 unidades até 2027.', esperado: { forca: ['sinal_medio', 'sinal_forte'], tipo_sinal: 'captou_investimento' } },
    { id: 's3', avatar: '🩺', empresa: 'Clínica Vida Plena', fonte: 'post do diretor', quando: 'há 20 min', texto: 'O chatbot que usamos hoje não entende nada do que os pacientes escrevem. Alguém indica uma solução melhor?', esperado: { forca: 'sinal_forte', tipo_sinal: 'reclamou_de_concorrente' } },
    { id: 's4', avatar: '👗', empresa: 'Moda Lume', fonte: 'post da empresa', quando: 'há 26 min', texto: 'Orgulho! Ganhamos o prêmio de sustentabilidade do varejo 2026 🌱', esperado: { forca: 'sem_sinal', tipo_sinal: 'nenhum' } },
    { id: 's5', avatar: '📚', empresa: 'Grupo Educa Mais', fonte: 'notícia', quando: 'há 31 min', texto: 'O Grupo Educa Mais anuncia a nova diretora de Experiência do Cliente, que vem do varejo com a missão de reduzir reclamações.', esperado: { forca: 'sinal_forte', tipo_sinal: 'troca_de_lideranca' } },
    { id: 's6', avatar: '🐶', empresa: 'Pet Center Amigo Fiel', fonte: 'post da empresa', quando: 'há 38 min', texto: 'Inauguramos a nossa 3ª loja! Venha conhecer no bairro Jardim das Flores.', esperado: { forca: ['sinal_medio', 'sem_sinal'], tipo_sinal: 'expansao' } },
    { id: 's7', avatar: '🏗️', empresa: 'Construtora Pedra Firme', fonte: 'vaga no LinkedIn', quando: 'há 44 min', texto: 'Vaga: engenheiro civil para obras residenciais em Goiânia.', esperado: { forca: 'sem_sinal', tipo_sinal: ['contratando', 'nenhum'] } },
    { id: 's8', avatar: '👓', empresa: 'Ótica Visão Clara', fonte: 'post da empresa', quando: 'há 50 min', texto: 'Feliz Dia do Cliente! Obrigado por fazer parte da nossa história ❤️', esperado: { forca: 'sem_sinal', tipo_sinal: 'nenhum' } },
    { id: 's9', avatar: '🧪', empresa: 'Laboratório DiagMais', fonte: 'notícia', quando: 'há 57 min', texto: 'O DiagMais vai abrir 40 unidades de coleta no interior de São Paulo em 2026 e prevê dobrar o número de pacientes atendidos.', esperado: { forca: 'sinal_forte', tipo_sinal: 'expansao' } },
    { id: 's10', avatar: '🛒', empresa: 'Supermercados Bom Preço', fonte: 'post da gerente de SAC', quando: 'há 1 h', texto: 'Recebemos 3 mil mensagens por dia no WhatsApp e a equipe não dá conta. A fila chega a 6 horas.', esperado: { forca: 'sinal_forte', tipo_sinal: 'dor_no_atendimento' } },
    { id: 's11', avatar: '🏠', empresa: 'Imobiliária Lar Doce Lar', fonte: 'vaga no LinkedIn', quando: 'há 1 h', texto: 'Vaga: desenvolvedor(a) front-end pleno para o nosso novo portal de imóveis.', esperado: { forca: ['sinal_medio', 'sem_sinal'], tipo_sinal: 'contratando' } },
    { id: 's12', avatar: '🏥', empresa: 'Hospital São Lucas do Vale', fonte: 'notícia', quando: 'há 1 h', texto: 'O hospital anunciou um novo diretor financeiro, vindo de uma rede de clínicas.', esperado: { forca: ['sinal_medio', 'sem_sinal'], tipo_sinal: 'troca_de_lideranca' } },
    { id: 's13', avatar: '🏋️', empresa: 'Academia CorpoAtivo', fonte: 'post da empresa', quando: 'há 2 h', texto: 'Bora treinar! 💪 Segunda-feira é dia de foco e disciplina.', esperado: { forca: 'sem_sinal', tipo_sinal: 'nenhum' } },
    { id: 's14', avatar: '💳', empresa: 'PagFácil', fonte: 'notícia', quando: 'há 2 h', texto: 'A fintech PagFácil recebeu R$ 80 milhões em investimento para ampliar o suporte a pequenos lojistas.', esperado: { forca: ['sinal_forte', 'sinal_medio'], tipo_sinal: 'captou_investimento' } },
    { id: 's15', avatar: '🗣️', empresa: 'Escolas de Idiomas Fale Já', fonte: 'post do diretor de operações', quando: 'há 2 h', texto: 'Depois de 2 anos com a ferramenta de atendimento TalkBot, estamos avaliando alternativas. Indicações?', esperado: { forca: 'sinal_forte', tipo_sinal: 'reclamou_de_concorrente' } },
    { id: 's16', avatar: '🦷', empresa: 'Clínica Odonto Sorriso', fonte: 'vaga no LinkedIn', quando: 'há 3 h', texto: 'Vaga: recepcionista para a unidade do Centro (1 vaga).', esperado: { forca: ['sinal_medio', 'sem_sinal'], tipo_sinal: 'contratando' } },
    { id: 's17', avatar: '🛋️', empresa: 'Casa & Cia Varejo', fonte: 'notícia', quando: 'há 3 h', texto: 'A Casa & Cia nomeou um novo diretor de atendimento, que promete reduzir pela metade as reclamações dos clientes.', esperado: { forca: 'sinal_forte', tipo_sinal: 'troca_de_lideranca' } },
    { id: 's18', avatar: '⚙️', empresa: 'Metalúrgica Forja Sul', fonte: 'post da empresa', quando: 'há 4 h', texto: 'A nova prensa hidráulica chegou! Mais capacidade para os nossos clientes industriais.', esperado: { forca: 'sem_sinal', tipo_sinal: ['nenhum', 'expansao'] } },
    { id: 's19', avatar: '🏫', empresa: 'Escola Horizonte', fonte: 'vaga no LinkedIn', quando: 'há 4 h', texto: 'Vaga: coordenador(a) de relacionamento com as famílias, para estruturar a nossa central de atendimento.', esperado: { forca: 'sinal_forte', tipo_sinal: 'contratando' } },
    { id: 's21', avatar: '🧺', empresa: 'Lavanderias Lava Bem', fonte: 'notícia', quando: 'há 5 h', texto: 'A Lava Bem vai franquear 120 lojas em 2027 e lançar agendamento de coleta pelo WhatsApp.', esperado: { forca: ['sinal_forte', 'sinal_medio'], tipo_sinal: 'expansao' } },
    { id: 's22', avatar: '📚', empresa: 'Colégio Nova Geração', fonte: 'post da empresa', quando: 'há 6 h', texto: 'Semana de provas: boa sorte, alunos! Estamos torcendo por vocês 📚', esperado: { forca: 'sem_sinal', tipo_sinal: 'nenhum' } },
    { id: 's20', avatar: '🍲', empresa: 'Delivery Sabor Caseiro', fonte: 'post da empresa', quando: 'há 5 h', texto: 'Fomos eleitos o melhor delivery do bairro pelo 3º ano seguido! Obrigado, vizinhança!', esperado: { forca: 'sem_sinal', tipo_sinal: 'nenhum' } },
  ],
};
