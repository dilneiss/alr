// Does the Source Really Say That? Jev compares each cited claim with its quote and labels it supported, partly supported, unsupported, or contradicted.
// To adapt: replace the claim/source pairs with your text and, if needed, adjust the `veredito` decision rules.
const LIMIAR = 0.7; // Below this confidence, send the pair for human review.

// A pair consists of a claim in the text and the source sentence it cites.
const par = (id, afirmacao, fonte, pagina, esperado) => ({ id, afirmacao, fonte, citacao: `📄 «${fonte}»`, onde: `relatório anual 2025, p. ${pagina}`, esperado });

export default {
  id: 'fonte-diz-isso',
  titulo: 'Does the Source Really Say That?',
  emoji: '🔍',
  categoria: 'construtores',
  ordem: 53,
  resumo: 'For every claim with a citation, Jev checks whether the quoted sentence supports what was said, and measures the overreach.',
  descricao: 'AI-written text (or a rushed draft) cites a source but may say something different. Jev compares each claim with its quote and labels it in a batch: supported, partly supported, unsupported, or contradicted. Low-confidence pairs go to a person for review.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#b8475f', acento2: '#7f8cf0' },
  origem: 'TypeSafe: citation-checking cookbook; tied with leading models on financial statement (10-K) claims in Vals',
  tarefa: 'check whether the cited source sentence supports each claim in a text',

  contexto: {
    texto_checado: 'Draft investment newsletter, written with AI assistance, about Ferragens Boa Obra S.A. (a fictional building-supply retailer in southern Brazil)',
    fonte: 'Ferragens Boa Obra S.A. 2025 annual report',
    regra: 'Compare only the claim with its cited sentence; do not use outside knowledge.',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', titulo: 'Does the source support it?',
      pergunta: 'Does the cited source sentence support the claim? Compare only the two; do not use outside knowledge. Rules: it says the same thing, even in different words → Supported (`sustenta`); it confirms part but the claim adds a number, deadline, certainty, record, or "all" not in the quote → Partly supported (`em_parte`); it discusses something else and neither confirms nor denies the central point → Unsupported (`nao_sustenta`); it says the opposite of the claim’s central point (opposite direction, negation, or incompatible fact) → Contradicted (`contradiz`).',
      opcoes: [
        { id: 'em_parte', rotulo: 'Partly supported', icone: '🌗', cor: '#fb923c', desc: 'The quote confirms part of the claim, but the claim goes further by adding a number, deadline, certainty, record, or "all".' },
        { id: 'contradiz', rotulo: 'Contradicted', icone: '❌', cor: '#f87171', desc: 'The source says the opposite of the claim’s central point: opposite direction (fell vs. rose), negation, or incompatible fact.' },
        { id: 'sustenta', rotulo: 'Supported', icone: '✅', cor: '#34d399', desc: 'The source says the same thing as the claim, even in different words, and the claim adds nothing.' },
        { id: 'nao_sustenta', rotulo: 'Unsupported', icone: '❔', cor: '#94a3b8', desc: 'The source discusses something else and neither confirms nor denies the claim’s central point.' },
      ],
    },
    {
      id: 'exagero', tipo: 'score', titulo: 'Overstatement',
      pergunta: 'How far does the claim go beyond what the cited sentence supports?',
      niveis: [
        { rotulo: 'none', desc: 'Says the same as the source or less: summarizes, is vaguer, or is more cautious.' },
        { rotulo: 'mild', desc: 'Stretches the quote a little: rounds a number or makes a small generalization.' },
        { rotulo: 'strong', desc: 'Goes much further: adds a number, deadline, certainty, record, or "all," or asserts something the source does not say.' },
      ],
    },
  ],

  fluxo: {
    colunas: 'veredito',
    rotuloItem: 'Claim to check',
    rotuloFila: 'Draft claims',
    lote: 3,
    ritmo: 3800,
    humano: { limiar: LIMIAR, rotulo: 'Human review', icone: '🙋' },
    cartao: { titulo: 'claim', texto: 'quote', meta: 'source location' },
    avatar: '📝',
    entrada: { placeholder: 'Paste the claim and source sentence. Example: Claim: sales doubled. Source: "sales grew 18% this year."', botao: 'Check' },
    rotuloFeitos: 'claims',
  },
  textoItem: (item) => `Claim: "${item.afirmacao}" | quoted source sentence: "${item.fonte}"`,

  aoDecidir(item, resp, extra) {
    const a = resp && resp.veredito;
    if (!a || !a.probabilities) return;
    extra.total = (extra.total || 0) + 1;
    if (Math.max(...Object.values(a.probabilities)) < LIMIAR) extra.revisar = (extra.revisar || 0) + 1;
    else if (a.choice !== 'sustenta') extra.problemas = (extra.problemas || 0) + 1;
  },

  resumoExtra(extra) {
    if (!extra.total) return [];
    return [
      { rotulo: 'claims with issues', valor: `${extra.problemas || 0} of ${extra.total}` },
      { rotulo: 'for human review', valor: String(extra.revisar || 0) },
    ];
  },

  dados: [
    par('f1', 'A receita da Boa Obra cresceu 12% em 2025.', 'A receita líquida atingiu R$ 1,12 bilhão em 2025, alta de 12% sobre 2024.', 4, { veredito: 'sustenta', exagero: 0 }),
    par('f2', 'A dívida da empresa caiu em 2025.', 'O endividamento líquido aumentou 15% no ano, para R$ 310 milhões, por causa da compra da fábrica de Joinville.', 9, { veredito: 'contradiz' }),
    par('f3', 'A Boa Obra vai abrir 30 lojas no Nordeste em 2026.', 'A companhia avalia oportunidades de expansão para o Nordeste nos próximos anos.', 15, { veredito: 'em_parte', exagero: 2 }),
    par('f4', 'A Boa Obra demitiu 200 funcionários em 2025.', 'O quadro de colaboradores encerrou o ano com 2.140 pessoas.', 21, { veredito: 'nao_sustenta' }),
    par('f5', 'Um quarto das vendas já vem da internet.', 'As vendas online responderam por 25% da receita em 2025.', 6, { veredito: 'sustenta', exagero: 0 }),
    par('f6', 'A empresa saiu do Paraná.', 'Em 2025, a Boa Obra inaugurou 4 lojas no Paraná.', 12, { veredito: 'contradiz' }),
    par('f7', 'Todas as lojas da rede venderam mais em 2025.', 'As vendas nas mesmas lojas cresceram 6% na média da rede.', 5, { veredito: 'em_parte' }),
    par('f8', 'As vendas para construtoras cresceram em 2025.', 'O segmento de construtoras representou 18% da receita do ano.', 7, { veredito: 'nao_sustenta' }),
    par('f9', 'A margem bruta caiu, pressionada pelo custo do aço e do frete.', 'A margem bruta recuou de 34% para 31%, pressionada pelo custo do aço e do frete.', 8, { veredito: 'sustenta', exagero: 0 }),
    par('f10', 'A presidente Marta Albuquerque deixa o cargo em 2026.', 'O conselho reconduziu Marta Albuquerque como presidente executiva até 2028.', 3, { veredito: 'contradiz' }),
    par('f11', 'A Boa Obra vai pagar dividendos recordes.', 'O conselho aprovou a distribuição de R$ 24 milhões em dividendos.', 10, { veredito: 'em_parte', exagero: 2 }),
    par('f12', 'A empresa passou a usar energia solar em parte das operações.', 'Três centros de distribuição passaram a usar painéis solares, que cobrem 40% do consumo deles.', 18, { veredito: 'sustenta', exagero: 0 }),
    par('f13', 'O aplicativo de fidelidade foi um sucesso estrondoso.', 'O aplicativo de fidelidade, lançado em março, terminou o ano com 380 mil clientes ativos.', 14),
    par('f14', 'A empresa enfrenta um processo trabalhista coletivo de grande porte.', 'Segundo a administração, não há processos trabalhistas relevantes em andamento.', 22, { veredito: 'contradiz' }),
    par('f15', 'A Boa Obra comprou uma fábrica em Joinville.', 'O endividamento líquido aumentou 15% no ano, para R$ 310 milhões, por causa da compra da fábrica de Joinville.', 9, { veredito: 'sustenta', exagero: 0 }),
    par('f16', 'A Boa Obra só começou a vender pela internet em 2025.', 'As vendas online, que existem desde 2019, responderam por 25% da receita em 2025.', 6, { veredito: 'contradiz' }),
    par('f17', 'A Boa Obra é a maior rede de material de construção do Brasil.', 'A Boa Obra está entre as cinco maiores redes de material de construção do Sul do país.', 2, { exagero: 2 }),
    par('f18', 'A empresa vai abrir capital na bolsa em 2026.', 'A Boa Obra encerrou 2025 com R$ 140 milhões em caixa.', 11, { veredito: 'nao_sustenta' }),
  ],
};
