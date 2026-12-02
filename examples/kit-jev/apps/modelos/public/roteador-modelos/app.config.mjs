// Model Router — before the expensive call, Jev picks the right model and effort for each request.
// To adapt: replace the options with the models you use (with the relative cost of each) and the sample requests.
const MODELOS = [
  { id: 'local', rotulo: 'Local model', icone: '🏠', custo: 0, desc: 'runs inside the company: MANDATORY when the request carries personal data (ID number, salary, health, customer data); otherwise, only very short tasks' },
  { id: 'rapido', rotulo: 'Fast model', icone: '🐇', custo: 1, desc: 'short, simple everyday task: summarize a short email, translate a sentence, fix spelling, write a short message' },
  { id: 'medio', rotulo: 'Mid model', icone: '🦊', custo: 5, desc: 'analysis of a long document, contract, spreadsheet with an error, formula, code, summary of a long report' },
  { id: 'topo', rotulo: 'Frontier model', icone: '🦉', custo: 25, desc: 'the most expensive: ONLY for complex strategy, tax or legal planning, expensive decisions, comparing many scenarios, reasoning with many steps' },
];

export default {
  id: 'roteador-modelos',
  titulo: 'Model Router',
  emoji: '🧭',
  categoria: 'construtores',
  ordem: 47,
  resumo: 'Before the expensive call, Jev picks the right model and effort for each request — and shows the savings.',
  descricao: 'Sending everything to the most expensive model is the fastest way to burn money. Jev reads each request in ~0.3 s, picks the cheapest model that solves it well and warns when there is sensitive data (which must stay on the local model).',
  marcas: ['imediato', 'lista fechada'],
  motor: 'agente',
  tema: { acento: '#a78bfa', acento2: '#22d3ee' },
  origem: 'already exists: jev-roteador (a Claude Code plugin)',

  contexto: {
    empresa: 'accounting firm with 20 people using AI every day',
    modelos: MODELOS.map((m) => `${m.rotulo}: ${m.desc}`),
  },

  decisoes: [
    {
      id: 'modelo', tipo: 'choice', titulo: 'Modelo escolhido',
      pergunta: 'Which model should handle this request? Rules: personal data → local model; short and simple task → fast model; long document, spreadsheet, formula or code → mid model; strategy, many scenarios or an expensive decision → frontier model.',
      opcoes: MODELOS.map((m) => ({ id: m.id, rotulo: m.rotulo, icone: m.icone, desc: m.desc })),
    },
    {
      id: 'esforco', tipo: 'score', titulo: 'Effort',
      pergunta: 'How much reasoning does this request need?',
      niveis: ['low', 'medium', 'high', 'maximum'],
    },
    {
      id: 'sensivel', tipo: 'noul', titulo: 'Sensitive data', rotulo: 'sensitive data', icone: '🔒', tom: 'ruim', limiar: 0.5,
      pergunta: 'Does the request contain personal or confidential data (ID number, salary, health, customer data) that should not leave the company?',
    },
  ],

  agente: {
    modo: 'roteador',
    veredito: 'modelo',
    titulo: 'Team requests coming in',
    subtitulo: 'each one goes to the right model',
    rotuloPedido: 'Request',
    ritmo: 1500,
  },

  aoDecidir(resp, entrada, ctx, cont) {
    const custo = Object.fromEntries(MODELOS.map((m) => [m.id, m.custo]));
    const n = Object.values(cont).reduce((s, x) => s + x, 0);
    if (!n) return '';
    const gasto = Object.entries(cont).reduce((s, [k, x]) => s + (custo[k] || 0) * x, 0);
    const tudoNoTopo = n * custo.topo;
    const eco = 1 - gasto / tudoNoTopo;
    return `<div class="mj-widget mj-painel-box"><h4>Savings vs "everything on the frontier model"</h4><div class="mj-contadores"><div class="mj-contador"><b style="color:var(--mj-bom)">${Math.round(eco * 100)}%</b><span>cheaper</span></div><div class="mj-contador"><b>${n}</b><span>requests routed</span></div></div></div>`;
  },

  roteiros: [
    {
      titulo: 'A day at the office',
      pedidos: [
        { texto: 'Resume esse e-mail do cliente em duas linhas.', esperado: { modelo: 'rapido' } },
        { texto: 'Calcula a folha de pagamento da Maria Silva, CPF 123.456.789-00, salário de R$ 7.800 com horas extras de outubro.', esperado: { modelo: 'local' } },
        { texto: 'Traduz para o inglês: "Segue a nota fiscal referente ao serviço prestado em setembro."', esperado: { modelo: 'rapido' } },
        { texto: 'Monta uma estratégia tributária para uma holding familiar com 3 empresas no lucro presumido e imóveis para alugar, comparando cenários para 2027.', esperado: { modelo: 'topo' } },
        { texto: 'Corrige a ortografia deste parágrafo do relatório.', esperado: { modelo: 'rapido' } },
        { texto: 'Lê esse contrato de 30 páginas e lista as cláusulas de multa e de reajuste.', esperado: { modelo: 'medio' } },
        { texto: 'Escreve uma mensagem de feliz aniversário para um cliente.', esperado: { modelo: 'rapido' } },
        { texto: 'Por que essa planilha está dando erro de referência circular na aba de impostos? Segue a fórmula.', esperado: { modelo: 'medio' } },
      ],
    },
  ],
};
