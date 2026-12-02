// A Statement That Sorts Itself — each raw statement line ("PAG*RANGOJA DELIVERY", "DARF 0190") goes to the right category, with "every month?" and "tax deductible?".
// To adapt: replace the categories (from your budget or chart of accounts) and paste lines from your own statement; the totals come from the code.
const brl = (v) => new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(v || 0);

const CATEGORIAS = [
  { id: 'alimentacao', rotulo: 'Food', icone: '🍽️', cor: '#f97316', desc: 'grocery store, bakery, butcher, restaurant, snack bar, food delivery' },
  { id: 'moradia', rotulo: 'Home', icone: '🏠', cor: '#60a5fa', desc: 'rent, building fees, electricity, water, gas, home internet' },
  { id: 'transporte', rotulo: 'Transport', icone: '🚗', cor: '#a78bfa', desc: 'fuel, ride-hailing, tolls, parking, bus, subway' },
  { id: 'saude_educacao', rotulo: 'Health and education', icone: '🩺', cor: '#34d399', desc: 'pharmacy, health plan, appointment, psychologist, exam, dentist, school, college, course' },
  { id: 'assinaturas', rotulo: 'Subscriptions', icone: '📺', cor: '#f472b6', desc: 'a service charged every month: video or music streaming, cloud, software, app, gym, club' },
  { id: 'impostos', rotulo: 'Taxes and fees', icone: '🧾', cor: '#facc15', desc: 'income tax slip, sole-proprietor monthly tax, property tax, vehicle tax, government fees and bills' },
  { id: 'outros', rotulo: 'Other', icone: '💬', cor: '#94a3b8', desc: 'transfer to a person with no reason written, cash withdrawal, or a purchase that fits nowhere else' },
];

const LINHAS = [
  { id: 'x1', data: '01/10', descricao: 'PIX ENVIADO IMOB CASA FORTE LTDA', valor: -2150.0, esperado: { categoria: 'moradia', recorrente: true, dedutivel_ir: false } },
  { id: 'x2', data: '01/10', descricao: 'PAG*RANGOJA DELIVERY', valor: -67.8, esperado: { categoria: 'alimentacao', recorrente: false, dedutivel_ir: false } },
  { id: 'x3', data: '02/10', descricao: 'DM*TELAPLAY ASSINAT', valor: -39.9, esperado: { categoria: 'assinaturas', recorrente: true, dedutivel_ir: false } },
  { id: 'x4', data: '03/10', descricao: 'DARF 0190 CARNE LEAO', valor: -812.44, esperado: { categoria: 'impostos', dedutivel_ir: false } },
  { id: 'x5', data: '04/10', descricao: 'POSTO ESTRELA DO SUL', valor: -250.0, esperado: { categoria: 'transporte', recorrente: false, dedutivel_ir: false } },
  { id: 'x6', data: '05/10', descricao: 'DROGARIA BOA SAUDE', valor: -86.35, esperado: { categoria: 'saude_educacao', recorrente: false, dedutivel_ir: false } },
  { id: 'x7', data: '05/10', descricao: 'PIX ENVIADO JOAO S', valor: -150.0, esperado: { categoria: 'outros', dedutivel_ir: false } },
  { id: 'x8', data: '06/10', descricao: 'PLANO VIDA PLENA SAUDE', valor: -689.0, esperado: { categoria: 'saude_educacao', recorrente: true, dedutivel_ir: true } },
  { id: 'x9', data: '07/10', descricao: 'VAIJA*CORRIDA', valor: -23.7, esperado: { categoria: 'transporte', recorrente: false } },
  { id: 'x10', data: '08/10', descricao: 'NUVEMDRIVE*200GB', valor: -9.9, esperado: { categoria: 'assinaturas', recorrente: true } },
  { id: 'x11', data: '09/10', descricao: 'SUPERMERC BOM PRECO 0231', valor: -412.18, esperado: { categoria: 'alimentacao', recorrente: false, dedutivel_ir: false } },
  { id: 'x12', data: '10/10', descricao: 'DAS SIMEI 10/2026', valor: -76.6, esperado: { categoria: 'impostos', recorrente: true, dedutivel_ir: false } },
  { id: 'x13', data: '10/10', descricao: 'ENERGIA LUZ DO VALE CONTA 10/26', valor: -198.43, esperado: { categoria: 'moradia', recorrente: true } },
  { id: 'x14', data: '12/10', descricao: 'ACADEMIA CORPO LIVRE MENSAL', valor: -119.9, esperado: { categoria: 'assinaturas', recorrente: true, dedutivel_ir: false } },
  { id: 'x15', data: '13/10', descricao: 'PIX ENVIADO DRA MARINA AZEVEDO PSICOLOGIA', valor: -250.0, esperado: { categoria: 'saude_educacao', dedutivel_ir: true } },
  { id: 'x16', data: '15/10', descricao: 'EC*JRS SERVICOS LTDA', valor: -120.0 }, // nobody knows what it is: no expectation, it goes to a person
  { id: 'x17', data: '18/10', descricao: 'ESCOLA VIVER E APRENDER MENSALID', valor: -1340.0, esperado: { categoria: 'saude_educacao', recorrente: true, dedutivel_ir: true } },
  { id: 'x18', data: '20/10', descricao: 'SAQUE 24H 0412', valor: -200.0, esperado: { categoria: 'outros', recorrente: false } },
  { id: 'x19', data: '22/10', descricao: 'SONORIFY*FAMILIA MUSICA', valor: -34.9, esperado: { categoria: 'assinaturas', recorrente: true } },
  { id: 'x20', data: '27/10', descricao: 'IPTU 2026 PARC 10/10 PREF MUN', valor: -143.0, esperado: { categoria: 'impostos', dedutivel_ir: false } },
];

export default {
  id: 'extrato-categoriza',
  titulo: 'A Statement That Sorts Itself',
  emoji: '🏦',
  categoria: 'dados',
  ordem: 40,
  resumo: 'Every raw bank line goes to the right category, with "is it every month?" and "is it tax deductible?", and at the end you see how much you pay in subscriptions.',
  descricao: '"PAG*RANGOJA DELIVERY", "DM*TELAPLAY" and "DARF 0190" mean nothing to a text rule. Jev reads each entry and picks a category from a closed list, flags what repeats every month and what can be deducted on the income tax return; the totals come from the code. The community categorized 34 months of statements in 20 seconds.',
  marcas: ['volume', 'lista fechada'],
  motor: 'fluxo',
  tema: { acento: '#12a679', acento2: '#fcd34d' },
  origem: 'community: 34 months of accounting categorized in 20 s',

  contexto: {
    conta: 'personal checking account: self-employed designer, sole proprietor, rents a home with a school-age daughter',
    mes: 'October 2026, outgoing only',
  },

  decisoes: [
    {
      id: 'categoria', tipo: 'choice', titulo: 'Categoria',
      pergunta: 'Which budget category does this statement entry belong to? Read the raw bank description ("PAG*", "PIX ENVIADO", "DM*", "DARF"…) and think about what was bought or paid. Choose "other" when there is no way to tell (e.g. a PIX to a person, with no reason written).',
      opcoes: CATEGORIAS,
    },
    {
      id: 'recorrente', tipo: 'noul', titulo: 'Every month', rotulo: 'every month', icone: '🔁', tom: 'info', limiar: 0.6,
      pergunta: 'Does this expense repeat every month with a similar amount (rent, utility bill, subscription, tuition, plan, monthly tax or installment)? One-off purchases (grocery, bakery, delivery, fuel, pharmacy, ride, withdrawal) do not count.',
    },
    {
      id: 'dedutivel_ir', tipo: 'noul', titulo: 'Tax deductible', rotulo: 'tax deductible', icone: '🧾', tom: 'bom', limiar: 0.6,
      pergunta: 'Can this expense be deducted on the personal income tax return? Deductible: medical appointment, psychologist, dentist, exam, health plan, hospital, school and college, PGBL private pension. NOT deductible: pharmacy and medicine, gym, open course, subscriptions, grocery, rent, transport and taxes.',
    },
  ],

  fluxo: {
    colunas: 'categoria',
    rotuloItem: 'Statement entry',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.7, rotulo: 'Ask the account owner', icone: '🙋' },
    cartao: { titulo: 'descricao', subtitulo: 'data', valor: 'valor' },
    entrada: { placeholder: 'Paste a line from your statement (e.g. "PAG*PADARIA CENTRAL 23,50") and see the category…', botao: 'Categorize' },
    rotuloFeitos: 'entries',
  },

  // what goes to Jev: the raw description, the date and the formatted amount (Jev does no math)
  textoItem: (x) => `${x.descricao} — ${x.data} — débito de ${brl(Math.abs(x.valor))}`,

  // totals from the code: by category, subscriptions, fixed costs and what is tax deductible
  aoDecidir(item, resp, extra) {
    if (typeof item.valor !== 'number') return;
    const v = Math.abs(item.valor);
    const c = resp.categoria && resp.categoria.choice;
    if (c) (extra.porCat ||= {})[c] = (extra.porCat[c] || 0) + v;
    if (c === 'assinaturas') extra.assinaturas = (extra.assinaturas || 0) + v;
    if (resp.recorrente && resp.recorrente.noul >= 0.6) extra.fixos = (extra.fixos || 0) + v;
    if (resp.dedutivel_ir && resp.dedutivel_ir.noul >= 0.6) extra.ir = (extra.ir || 0) + v;
  },
  resumoExtra: (extra) => [
    { rotulo: 'subscriptions per month', valor: brl(extra.assinaturas) },
    { rotulo: 'recurring expenses', valor: brl(extra.fixos) },
    { rotulo: 'tax deductible', valor: brl(extra.ir) },
  ],

  dados: LINHAS,
};
