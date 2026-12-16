// Search Term Cleanup: each Google Ads search term is kept, excluded, or reviewed, and the app totals the budget no longer wasted.
// To adapt: replace the context with your product, update the `acao` decision rules, and add search terms, clicks, and spend to `dados`.
const LIMIAR_AUTO = 0.7;  // Count savings only when Jev excludes a term with at least 70% confidence.
const reais = (v) => (v || 0).toLocaleString('en-US', { style: 'currency', currency: 'BRL' });

export default {
  id: 'faxina-termos',
  titulo: 'Search Term Cleanup',
  emoji: '🧹',
  categoria: 'vendas',
  ordem: 30,
  resumo: 'The Google Ads search terms report goes through Jev: whatever never becomes a student gets negated and the budget saved shows up at the end.',
  descricao: 'Jev reads each search term that triggered the ad and decides whether to keep it, exclude it, or send it for review, based on the searcher’s intent. Code adds up spend on confidently excluded terms: budget no longer wasted each month on searches like “free English” or “translator.”',
  marcas: ['volume', 'closed list', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#059669', acento2: '#facc15' },

  contexto: {
    produto: 'Fluent Já — online English course for adults, with live and recorded classes, R$ 149 per month',
    campanha: 'Google Ads Search Network, search terms report for the last 30 days',
    objetivo: 'exclude search terms that spend budget but never lead to enrollment',
  },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', titulo: 'Action',
      pergunta: 'What should we do with this search term in the online English course campaign for adults? Rules: someone looking to take, compare, or pay for an online English course or class → keep; a search for something free, a job, translation or word meaning, song lyrics, another language, in-person classes, or a course for children → exclude; a term too broad to reveal course intent → review.',
      opcoes: [
        { id: 'manter', rotulo: 'Keep', icone: '✅', cor: '#34d399', desc: 'Search from someone looking to take, compare, or pay for an online English course for adults.' },
        { id: 'negativar', rotulo: 'Exclude', icone: '⛔', cor: '#f87171', desc: 'Search unlikely to become a paying student: free content, jobs, translation, song lyrics, another language, in-person classes, or children’s courses.' },
        { id: 'revisar', rotulo: 'Review', icone: '🤔', cor: '#fbbf24', desc: 'A broad or ambiguous term that does not reveal whether the person wants a course.' },
      ],
    },
    {
      id: 'intencao', tipo: 'choice', titulo: 'Intent',
      pergunta: 'What is the searcher’s intent?',
      opcoes: [
        { id: 'comprar', rotulo: 'purchase', icone: '💳', tom: 'bom', desc: 'Wants to enroll in a course: price, enrollment, registration, or a course with a certificate.' },
        { id: 'pesquisar', rotulo: 'research', icone: '🔎', tom: 'info', desc: 'Compares options or wants to know whether a course is worthwhile, trustworthy, or how it works.' },
        { id: 'gratis', rotulo: 'free', icone: '🆓', tom: 'ruim', desc: 'Wants something free: a class, workbook, app, or other material.' },
        { id: 'emprego', rotulo: 'job', icone: '💼', tom: 'ruim', desc: 'Looking for a job or work, such as teaching or translation.' },
        { id: 'traduzir', rotulo: 'translation', icone: '🔤', tom: 'ruim', desc: 'Wants to translate a text, word, or song lyric.' },
        { id: 'outro', rotulo: 'other', icone: '💬', tom: 'medio', desc: 'Another language, audience, or intent that cannot be determined.' },
      ],
    },
  ],

  fluxo: {
    colunas: 'acao',
    rotuloItem: 'Search term',
    lote: 4,
    ritmo: 3600,
    cartao: { titulo: 'term', subtitulo: 'performance', valor: 'spend' },
    avatar: '🔍',
    entrada: { placeholder: 'Enter a search term (e.g., "affordable online English course") to see what to do with it…', botao: 'Decide' },
    rotuloFeitos: 'terms',
    rotuloFila: 'Search terms · last 30 days',
  },
  textoItem: (t) => t.termo,

  cartaoExtra(item, resp) {
    const a = resp.acao;
    if (!a || a.choice !== 'negativar' || typeof item.gasto !== 'number') return '';
    return (a.probabilities[a.choice] || 0) >= LIMIAR_AUTO
      ? `<span class="mj-chip bom">💰 saves ${reais(item.gasto)}/month</span>`
      : '<span class="mj-chip medio">review before excluding</span>';
  },
  aoDecidir(item, resp, extra) {
    const a = resp.acao;
    extra.total = (extra.total || 0) + 1;
    if (a && a.choice === 'negativar' && (a.probabilities[a.choice] || 0) >= LIMIAR_AUTO && typeof item.gasto === 'number') {
      extra.economia = (extra.economia || 0) + item.gasto;
      extra.negativados = (extra.negativados || 0) + 1;
    }
  },
  resumoExtra(extra) {
    if (!extra.total) return [];
    return [
      { rotulo: 'budget saved/month', valor: reais(extra.economia) },
      { rotulo: 'automatically excluded', valor: `${extra.negativados || 0} of ${extra.total}` },
    ];
  },

  dados: [
    { id: 't1', termo: 'curso de inglês online para adultos', desempenho: '128 cliques · 9 matrículas', gasto: 307.2, esperado: { acao: 'manter', intencao: 'comprar' } },
    { id: 't2', termo: 'inglês grátis', desempenho: '96 cliques · 0 matrículas', gasto: 172.8, esperado: { acao: 'negativar', intencao: 'gratis' } },
    { id: 't3', termo: 'vaga professor de inglês home office', desempenho: '41 cliques · 0 matrículas', gasto: 77.9, esperado: { acao: 'negativar', intencao: 'emprego' } },
    { id: 't4', termo: 'como se diz obrigado em inglês', desempenho: '63 cliques · 0 matrículas', gasto: 50.4, esperado: { acao: 'negativar', intencao: 'traduzir' } },
    { id: 't5', termo: 'curso de inglês online preço', desempenho: '87 cliques · 7 matrículas', gasto: 226.2, esperado: { acao: 'manter', intencao: 'comprar' } },
    { id: 't6', termo: 'curso de espanhol online', desempenho: '22 cliques · 0 matrículas', gasto: 48.4, esperado: { acao: 'negativar', intencao: 'outro' } },
    { id: 't7', termo: 'inglês', desempenho: '54 cliques · 1 matrícula', gasto: 81.0, esperado: { acao: 'revisar' } },
    { id: 't8', termo: 'melhor curso de inglês online vale a pena', desempenho: '46 cliques · 2 matrículas', gasto: 119.6, esperado: { acao: 'manter', intencao: 'pesquisar' } },
    { id: 't9', termo: 'tradutor inglês português', desempenho: '112 cliques · 0 matrículas', gasto: 89.6, esperado: { acao: 'negativar', intencao: 'traduzir' } },
    { id: 't10', termo: 'aula de inglês ao vivo para o trabalho', desempenho: '31 cliques · 3 matrículas', gasto: 86.8, esperado: { acao: 'manter', intencao: 'comprar' } },
    { id: 't11', termo: 'baixar apostila de inglês pdf grátis', desempenho: '58 cliques · 0 matrículas', gasto: 69.6, esperado: { acao: 'negativar', intencao: 'gratis' } },
    { id: 't12', termo: 'curso de inglês presencial em campinas', desempenho: '19 cliques · 0 matrículas', gasto: 45.6, esperado: { acao: 'negativar' } },
    { id: 't23', termo: 'intercâmbio no canadá', desempenho: '38 cliques · 0 matrículas', gasto: 91.2, esperado: { acao: ['negativar', 'revisar'], intencao: ['pesquisar', 'outro'] } },
    { id: 't13', termo: 'inglês para viagem rápido', desempenho: '27 cliques · 1 matrícula', gasto: 59.4, esperado: { acao: ['manter', 'revisar'] } },
    { id: 't14', termo: 'letra de música em inglês traduzida', desempenho: '35 cliques · 0 matrículas', gasto: 28.0, esperado: { acao: 'negativar', intencao: 'traduzir' } },
    { id: 't15', termo: 'fluent já é confiável', desempenho: '17 cliques · 2 matrículas', gasto: 25.5, esperado: { acao: 'manter', intencao: 'pesquisar' } },
    { id: 't16', termo: 'teste de nível de inglês', desempenho: '39 cliques · 1 matrícula', gasto: 70.2, esperado: { acao: ['revisar', 'manter'] } },
    { id: 't17', termo: 'trabalhar como tradutor de inglês', desempenho: '24 cliques · 0 matrículas', gasto: 43.2, esperado: { acao: 'negativar', intencao: 'emprego' } },
    { id: 't18', termo: 'curso de inglês com certificado', desempenho: '44 cliques · 4 matrículas', gasto: 110.0, esperado: { acao: 'manter', intencao: 'comprar' } },
    { id: 't19', termo: 'aplicativo de inglês gratuito', desempenho: '71 cliques · 0 matrículas', gasto: 85.2, esperado: { acao: 'negativar', intencao: 'gratis' } },
    { id: 't20', termo: 'inglês kids', desempenho: '26 cliques · 0 matrículas', gasto: 41.6, esperado: { acao: 'negativar' } },
    { id: 't21', termo: 'quanto custa aprender inglês', desempenho: '33 cliques · 2 matrículas', gasto: 79.2, esperado: { acao: 'manter', intencao: ['comprar', 'pesquisar'] } },
    { id: 't22', termo: 'ingles online barato', desempenho: '52 cliques · 3 matrículas', gasto: 130.0, esperado: { acao: 'manter', intencao: 'comprar' } },
  ],
};
