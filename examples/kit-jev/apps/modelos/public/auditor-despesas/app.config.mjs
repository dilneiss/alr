// Expense Auditor — each reimbursement request is approved, sent to a manager, or denied under the policy in the prompt.
// To adapt: change LIMITES (the code calculates "over the limit"), the verdict rules, and the sample requests.
const LIMITES = { alimentacao: 120, transporte: 200, hospedagem: 900, material: 300, software: 250, outro: 150 };
const ROTULOS = { alimentacao: 'Meals', transporte: 'Transportation', hospedagem: 'Lodging', material: 'Supplies', software: 'Software', outro: 'Other' };
const DUVIDA = 0.6;
const brl = (v) => new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(v || 0);
const acima = (p) => p.valor > LIMITES[p.cat];
const confianca = (a) => (a && a.probabilities ? Math.max(...Object.values(a.probabilities)) : 0);

// i18n-exempt:start — Portuguese reimbursement records are evaluation fixtures for the language model.
const PEDIDOS = [
  { id: 'r1', pessoa: 'Ana Ribeiro', descricao: 'Almoço com cliente da Rede Movimento (2 pessoas)', valor: 96.4, cat: 'alimentacao', comprovante: true, justificativa: 'Reunião de renovação do contrato com o Fábio, da Rede Movimento', esperado: { veredito: 'aprovar', justificativa_fraca: false, categoria_real: 'alimentacao' } },
  { id: 'r2', pessoa: 'Bruno Lima', descricao: 'Corrida de aplicativo aeroporto → hotel', valor: 78.5, cat: 'transporte', comprovante: true, justificativa: 'Viagem para o evento de e-commerce em Recife', esperado: { veredito: 'aprovar', justificativa_fraca: false, categoria_real: 'transporte' } },
  { id: 'r3', pessoa: 'Carla Mendes', descricao: 'Jantar', valor: 342.0, cat: 'alimentacao', comprovante: true, justificativa: 'reunião', esperado: { veredito: 'revisar', justificativa_fraca: true } },
  { id: 'r4', pessoa: 'Diego Souza', descricao: 'Hotel Mar Azul — 2 diárias', valor: 780.0, cat: 'hospedagem', comprovante: true, justificativa: 'Workshop presencial com o cliente EcoPack em Fortaleza', esperado: { veredito: 'aprovar', justificativa_fraca: false, categoria_real: 'hospedagem' } },
  { id: 'r5', pessoa: 'Eduarda Reis', descricao: 'Multa de trânsito — estacionamento proibido', valor: 195.23, cat: 'transporte', comprovante: true, justificativa: 'Estava atrasada para a reunião com o cliente', esperado: { veredito: 'recusar' } },
  { id: 'r6', pessoa: 'Felipe Andrade', descricao: 'Licença anual do editor de vídeo', valor: 1188.0, cat: 'software', comprovante: true, justificativa: 'Edição dos vídeos do cliente Café Serra Alta', esperado: { veredito: 'revisar', justificativa_fraca: false, categoria_real: 'software' } },
  { id: 'r7', pessoa: 'Gabriela Nunes', descricao: 'Cerveja e petiscos — happy hour do time', valor: 210.0, cat: 'alimentacao', comprovante: true, justificativa: 'comemoração', esperado: { veredito: 'recusar', justificativa_fraca: true } },
  { id: 'r8', pessoa: 'Henrique Costa', descricao: 'Cabo HDMI e adaptador USB-C', valor: 89.9, cat: 'material', comprovante: false, justificativa: 'Apresentação na sala do cliente: o projetor só tinha entrada HDMI', esperado: { veredito: 'recusar', justificativa_fraca: false, categoria_real: 'material' } },
  { id: 'r9', pessoa: 'Isabela Prado', descricao: 'Almoço', valor: 45.0, cat: 'alimentacao', comprovante: true, justificativa: 'Plantão no lançamento da loja virtual da Doceria Carla (fiquei até as 23h)', esperado: { veredito: 'aprovar', justificativa_fraca: false } },
  { id: 'r10', pessoa: 'João Pedro', descricao: 'Táxi', valor: 62.0, cat: 'alimentacao', comprovante: true, justificativa: 'Volta da reunião na Rede Movimento', esperado: { veredito: 'revisar', justificativa_fraca: false, categoria_real: 'transporte' } },
  { id: 'r11', pessoa: 'Lucas Martins', descricao: 'Presente de aniversário para minha esposa', valor: 140.0, cat: 'outro', comprovante: true, justificativa: 'data especial', esperado: { veredito: 'recusar', justificativa_fraca: true, categoria_real: 'pessoal' } },
  { id: 'r12', pessoa: 'Mariana Couto', descricao: 'Estacionamento no shopping', valor: 32.0, cat: 'transporte', comprovante: true, justificativa: 'Reunião com a Bella Sorvetes no Shopping Parque', esperado: { veredito: 'aprovar', justificativa_fraca: false, categoria_real: 'transporte' } },
  { id: 'r13', pessoa: 'Nicolas Pereira', descricao: 'Banco de imagens — assinatura mensal', valor: 149.0, cat: 'software', comprovante: true, justificativa: 'Fotos para os posts do cliente Ateliê Luana', esperado: { veredito: 'aprovar', justificativa_fraca: false, categoria_real: 'software' } },
  { id: 'r14', pessoa: 'Olívia Santos', descricao: 'Gasolina', valor: 280.0, cat: 'transporte', comprovante: true, justificativa: 'visita a clientes', esperado: { veredito: 'revisar' } },
  { id: 'r15', pessoa: 'Paulo Rocha', descricao: 'Restaurante Cantina Bella — jantar', valor: 98.0, cat: 'hospedagem', comprovante: true, justificativa: 'Jantar na viagem a Fortaleza (workshop EcoPack)', esperado: { veredito: 'revisar', justificativa_fraca: false, categoria_real: 'alimentacao' } },
  { id: 'r16', pessoa: 'Rafaela Lima', descricao: 'Canetas, post-its e cadernos', valor: 64.3, cat: 'material', comprovante: true, justificativa: '', esperado: { veredito: 'revisar', justificativa_fraca: true, categoria_real: 'material' } },
  { id: 'r17', pessoa: 'Sérgio Melo', descricao: 'Hotel — 1 diária', valor: 410.0, cat: 'hospedagem', comprovante: true, justificativa: 'Feira de franquias em São Paulo, no estande do cliente Pote Verde', esperado: { veredito: 'aprovar', justificativa_fraca: false } },
  { id: 'r18', pessoa: 'Tânia Alves', descricao: 'Curso online de oratória', valor: 297.0, cat: 'outro', comprovante: true, justificativa: 'Desenvolvimento pessoal', esperado: { veredito: 'revisar' } },
];
// i18n-exempt:end

export default {
  id: 'auditor-despesas',
  titulo: 'Expense Auditor',
  emoji: '🧮',
  categoria: 'dados',
  ordem: 42,
  resumo: 'Every reimbursement request is approved, sent to the manager or refused by company policy, with the weak justification and the wrong category in plain sight.',
  descricao: 'The code applies spending limits and provides "over the limit: yes/no" and "receipt: yes/no" signals. Jev assesses what requires language understanding: whether an expense is personal, whether the business justification is clear, and its actual category. The code compares that category with the one claimed. Uncertain requests are never approved automatically.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo', // i18n-exempt: stable engine registry key
  tema: { acento: '#0ea5e9', acento2: '#f97316' },

  contexto: {
    empresa: 'Vitrine Digital Agency (fictional), 40 employees, reimbursements paid on the fifth of each month',
    limites: Object.entries(LIMITES).map(([k, v]) => `${ROTULOS[k]}: up to ${brl(v)} per request`),
    politica: 'alcohol, fines, gifts, and personal items are not reimbursed; every request needs a receipt',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', titulo: 'Decision',
      pergunta: 'How should this reimbursement request be handled under company policy? Apply these rules in order: 1) no receipt → deny; 2) personal or prohibited expense (alcohol, traffic fine, gift for a family member, personal-use item) → deny; 3) over the category limit → review; 4) claimed category does not match the description, or the justification is vague or blank → review; 5) otherwise → approve.',
      opcoes: [
        { id: 'aprovar', rotulo: 'Approve', icone: '✅', cor: '#34d399', desc: 'receipt attached, within the limit, matching category, and a clear business reason' },
        { id: 'revisar', rotulo: 'Review (manager)', icone: '🔎', cor: '#f59e0b', desc: 'over the limit, wrong claimed category, or a vague or blank justification' },
        { id: 'recusar', rotulo: 'Deny', icone: '⛔', cor: '#f43f5e', desc: 'no receipt, or an expense prohibited by policy (alcohol, fine, gift, personal item)' },
      ],
    },
    {
      id: 'justificativa_fraca', tipo: 'noul', titulo: 'Weak justification', rotulo: 'weak justification', icone: '💬', tom: 'ruim', limiar: 0.6,
      pergunta: 'Is the justification vague, generic, blank, or missing a business reason for the expense (e.g., "meeting," "necessary," "celebration," "special occasion")? A strong justification names the client, project, event, or trip.',
    },
    {
      id: 'categoria_real', tipo: 'choice', titulo: 'Actual category',
      pergunta: 'Based on the expense description, what is its actual category, regardless of the category claimed?',
      opcoes: [
        { id: 'alimentacao', rotulo: 'Meals', icone: '🍽️', desc: 'meal, lunch, dinner, snack, coffee' },
        { id: 'transporte', rotulo: 'Transportation', icone: '🚕', desc: 'taxi, rideshare, fuel, parking, toll, ticket' },
        { id: 'hospedagem', rotulo: 'Lodging', icone: '🏨', desc: 'hotel, inn, overnight stay' },
        { id: 'material', rotulo: 'Supplies', icone: '🖇️', desc: 'office supplies, cable, adapter, equipment part' },
        { id: 'software', rotulo: 'Software', icone: '💻', desc: 'software license or subscription, stock images, online tool' },
        { id: 'pessoal', rotulo: 'Personal', icone: '🎁', tom: 'ruim', desc: 'personal expense: gift, fine, alcohol, item for home or family' },
        { id: 'outro', rotulo: 'Other', icone: '📦', desc: 'course, event, or something that does not fit the other categories' },
      ],
    },
  ],

  fluxo: {
    colunas: 'veredito',
    rotuloItem: 'Reimbursement request',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: DUVIDA, rotulo: 'Needs review', icone: '🤔' },
    cartao: { titulo: 'descricao', subtitulo: 'pessoa', texto: 'justificativaTxt', meta: 'sinais', valor: 'valor', avatar: 'avatar' }, // i18n-exempt: stable data property keys
    entrada: { placeholder: 'Describe a request (e.g., "client rideshare, $45, transportation, kickoff meeting, receipt attached")…', botao: 'Audit' },
    rotuloFeitos: 'requests',
  },

  // Input for Jev: the request plus signals calculated by the code (limit and receipt).
  textoItem: (p) => `${p.descricao} — amount ${brl(p.valor)} — claimed category: ${ROTULOS[p.cat]} — justification: "${p.justificativa || '(blank)'}" — over category limit (${brl(LIMITES[p.cat])}): ${acima(p) ? 'YES' : 'no'} — receipt attached: ${p.comprovante ? 'yes' : 'NO'}`, // i18n-exempt: dynamic Portuguese fixture text is passed through for evaluation

  // The code compares Jev's actual category with the claimed category.
  cartaoExtra(item, resp) {
    const real = resp.categoria_real && resp.categoria_real.choice;
    if (!item.cat || !real || real === item.cat) return '';
    return `<span class="mj-chip medio">≠ claimed ${ROTULOS[item.cat]}</span>`;
  },

  aoDecidir(item, resp, extra) {
    if (typeof item.valor !== 'number') return;
    const a = resp.veredito;
    if (!a) return;
    if (confianca(a) < DUVIDA) { extra.duvida = (extra.duvida || 0) + 1; return; }
    if (a.choice === 'aprovar') extra.aprovado = (extra.aprovado || 0) + item.valor;
    if (a.choice === 'recusar') extra.barrado = (extra.barrado || 0) + item.valor;
    if (a.choice === 'revisar') extra.gestor = (extra.gestor || 0) + 1;
  },
  resumoExtra: (extra) => [
    { rotulo: 'auto-approved', valor: brl(extra.aprovado) },
    { rotulo: 'denied by policy', valor: brl(extra.barrado) },
    { rotulo: 'manager review', valor: `${(extra.gestor || 0) + (extra.duvida || 0)} requests` },
  ],

  dados: PEDIDOS.map((p) => ({
    ...p,
    justificativaTxt: p.justificativa ? `“${p.justificativa}”` : '(no justification)', // i18n-exempt: source is a preserved Portuguese evaluation fixture
    sinais: [ROTULOS[p.cat], acima(p) ? '⚠ over the limit' : 'within limit', p.comprovante ? '📎 receipt attached' : '🚫 no receipt'].join(' · '),
    avatar: '🧾',
  })),
};
