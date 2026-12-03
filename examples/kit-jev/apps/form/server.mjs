// Form that Qualifies — a B2B "Typeform" that qualifies the lead WHILE they type.
// At every typing pause (and on every answer), Jev receives the answers so far (including the text being
// typed) and answers 9 questions in a single call: qualification, BANT (4 scales), 30-day purchase,
// curious/student, process area and the next commercial step (on final submit, +1: improper content).
// The end of the form changes with the chosen next step.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError } from '../../shared/server/kit.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime');
fs.mkdirSync(DATA_DIR, { recursive: true });
const LEADS_FILE = path.join(DATA_DIR, 'leads.json');
const MAX_LEADS = 500;
const MAX_IDADE_MS = 7 * 24 * 3600 * 1000;

// ---------------------------------------------------------------------------------------------------------------
// The form (the same definition feeds the interface and the state sent to Jev)
// ---------------------------------------------------------------------------------------------------------------
const CAMPOS = [
  { id: 'nome_empresa', curto: 'Name', tipo: 'texto', max: 120, rotulo: 'name and company',
    titulo: 'To start: what is your name and your company name?',
    ajuda: 'That way the expert already knows who they will be talking to.',
    placeholder: 'E.g.: Carla Souza, Rota Sul Transport' },
  { id: 'cargo', curto: 'Role', tipo: 'texto', max: 100, rotulo: 'role',
    titulo: 'What is your role?',
    ajuda: 'Helps understand your part in the project.',
    placeholder: 'E.g.: Director of Operations',
    sugestoes: ['CEO / owner', 'Director', 'Manager', 'Analyst', 'Student'] },
  { id: 'porte', curto: 'Size', tipo: 'opcoes', rotulo: 'company size (employees)',
    titulo: 'How many people work at the company?',
    ajuda: 'Pick a range.',
    opcoes: ['I do not have a company yet', '1–10', '11–50', '51–200', '201–1,000', 'More than 1,000'] },
  { id: 'processo', curto: 'Process', tipo: 'longo', max: 1200, rotulo: 'process you want to automate with AI',
    titulo: 'Which process do you want to automate with AI?',
    ajuda: 'Describe what happens today: who does it, how long it takes, what goes wrong.',
    placeholder: 'E.g.: our team answers 300 quote requests a day on WhatsApp and it takes hours…' },
  { id: 'custo', curto: 'Cost', tipo: 'texto', max: 240, rotulo: 'how much the problem costs per month',
    titulo: 'How much does this problem cost per month today?',
    ajuda: 'An estimate is enough: team hours, rework, lost sales…',
    placeholder: 'E.g.: 3 full-time people, about $25,000 a month' },
  { id: 'orcamento', curto: 'Budget', tipo: 'opcoes', rotulo: 'project budget',
    titulo: 'How much do you plan to invest in the project?',
    ajuda: 'An approximate range, just to size the proposal.',
    opcoes: ['No budget yet', 'Up to $5,000', 'From $5,000 to $20,000', 'From $20,000 to $50,000', 'From $50,000 to $150,000', 'Above $150,000'] },
  { id: 'prazo', curto: 'Timeline', tipo: 'texto', max: 200, rotulo: 'timeline to have it running',
    titulo: 'When do you need this running?',
    ajuda: 'Is there an important date or event on the way?',
    placeholder: 'E.g.: before Black Friday',
    sugestoes: ['This month', 'Within 3 months', 'This half of the year', 'No rush, I am just researching'] },
  { id: 'decisao', curto: 'Decision', tipo: 'texto', max: 240, rotulo: 'who takes part in the decision',
    titulo: 'Who else takes part in the decision?',
    ajuda: 'Partners, board, finance, IT…',
    placeholder: 'E.g.: I decide together with our CFO',
    sugestoes: ['Just me', 'Me and my partner', 'I need to take it to the board', 'I am not the one who decides'] },
];

// ---------------------------------------------------------------------------------------------------------------
// Questions to Jev — the criteria ARE the commercial policy
// ---------------------------------------------------------------------------------------------------------------
const QUALIFICACAO = {
  altamente_qualificado: 'Hot lead: a real company with a concrete, expensive process to automate, a budget that fits a tailored project (above $20,000), the respondent decides or decides together, and wants to start within 3 months',
  qualificado: 'Good lead with one weak point: real company and concrete need, but uncertain or mid-size budget, a longer timeline, or depends on other people to decide',
  morno: 'Real interest but immature: vague or poorly defined need, no budget or no timeline; needs to mature before a sales conversation',
  desqualificado: 'Not a buyer: student, curious onlooker, person without a company, out-of-scope request, test answers or nonsense',
};
const QUALIF_LABEL = { altamente_qualificado: 'Highly qualified', qualificado: 'Qualified', morno: 'Warm', desqualificado: 'Disqualified' };

const PROXIMO = {
  agendar_reuniao_especialista: 'Book a meeting with an expert: hot lead from a mid-size or large company, clear and expensive pain, budget and decision maker present, wants to start soon',
  enviar_proposta_expressa: 'Send an express proposal by email: good lead with a clear need and a simple scope or a mid-size budget; a ready proposal closes it without a meeting',
  oferecer_curso_online: 'Offer the online course: very small company, freelancer or low budget (up to ~$5,000) who can learn to do it alone with AI',
  nutrir_com_conteudo: 'Nurture with content: real but immature interest, no budget now, a distant timeline or the need to convince the board; talk again later',
  descartar_com_educacao: 'Politely discard: not a customer — student, curious onlooker without a company, out-of-scope request, test or nonsense answers',
};
const PROXIMO_LABEL = {
  agendar_reuniao_especialista: 'Book a meeting with an expert', enviar_proposta_expressa: 'Send an express proposal',
  oferecer_curso_online: 'Offer the online course', nutrir_com_conteudo: 'Nurture with content', descartar_com_educacao: 'Politely discard',
};

const AREAS = {
  atendimento: 'Customer support: call center, WhatsApp, help desk, questions and order status',
  vendas: 'Sales: prospecting, lead qualification, quotes, CRM and commercial follow-up',
  marketing: 'Marketing: content, social media, ads and email marketing',
  financeiro: 'Finance and back office: invoices, bank reconciliation, accounts payable and receivable, collections',
  operacoes: 'Operations and logistics: inventory, orders, deliveries, production and scheduling',
  rh: 'HR and people: recruiting, resume screening, onboarding and payroll',
  dados_ti: 'Data and IT: reports, dashboards, internal documents and integrations between systems',
  indefinido: 'No process defined yet: just curiosity, study or learning',
};
const AREA_LABEL = { atendimento: 'Support', vendas: 'Sales', marketing: 'Marketing', financeiro: 'Finance', operacoes: 'Operations', rh: 'HR', dados_ti: 'Data & IT', indefinido: 'Undefined' };

// BANT: [id, label, instruction, 4 levels (0–3), short level labels]
const BANT = [
  ['orcamento', 'Budget', 'How much budget does this lead have available to hire an AI implementation project?', [
    'No budget: no funds, does not know, has not answered yet, or is an individual/student',
    'Small or uncertain: up to $5,000, "it depends", or will still ask someone for funds',
    'Reasonable: between $5,000 and $50,000, with a clear willingness to invest',
    'High and available: above $50,000, budget already approved or reserved',
  ], ['no budget', 'uncertain', 'reasonable', 'high']],
  ['autoridade', 'Authority', 'How much decision power over this hiring does the person answering have?', [
    'None: student, intern, curious onlooker, or the role is not known yet',
    'Influencer: takes the idea to someone else who decides (analyst, manager without authority)',
    'Decides together: director or manager who approves with a partner, CFO or board',
    'Final decision maker: owner, CEO or partner who signs the contract',
  ], ['none', 'influences', 'decides together', 'decision maker']],
  ['necessidade', 'Need', 'How concrete and expensive is the pain this lead wants to solve with AI?', [
    'None: just curiosity, study, or has not described any process yet',
    'Vague: generic idea ("use AI"), with no defined process or impact',
    'Clear: specific process described, with moderate impact',
    'Critical: specific process with high volume and a relevant monthly cost (tens of thousands of dollars) or customer loss',
  ], ['none', 'vague', 'clear', 'critical']],
  ['urgencia_prazo', 'Urgency', 'How urgent is the timeline for the project to be running?', [
    'No timeline: just researching, "one day", or has not said yet',
    'Long: more than 6 months, next year, or depends on approvals',
    'Medium: in the next 2 to 6 months',
    'Urgent: must be running within 60 days or has a defined date/event',
  ], ['no timeline', 'long', 'medium', 'urgent']],
];

function perguntas({ final = false } = {}) {
  const q = {
    qualificacao: { type: 'choice', instructions: 'How well is this B2B lead qualified to hire a tailored AI implementation project, considering only what has been answered so far?', criteria: QUALIFICACAO },
    compra_30_dias: { type: 'noul', instructions: 'Will this lead close a tailored AI implementation project within the next 30 days?', criteria: { true: 'Will hire within 30 days: real company, expensive pain, budget, decision maker and urgency', false: 'Will not hire within 30 days' } },
    curioso_ou_estudante: { type: 'noul', instructions: 'Is the person answering a student, curious onlooker, researcher or someone without a company and without real intent to hire?', criteria: { true: 'Student, curious onlooker or no company', false: 'Professional from a real company evaluating a hire' } },
    proximo_passo: { type: 'choice', instructions: 'What should be the next commercial step with this lead?', criteria: PROXIMO },
    area: { type: 'choice', instructions: 'In which area of the company is the process the lead wants to automate?', criteria: AREAS },
  };
  for (const [id, , instr, niveis] of BANT) q[id] = { type: 'score', instructions: instr, criteria: niveis };
  if (final) q.improprio = { type: 'noul', instructions: 'Do the answers contain insults, sexual content, hate speech, spam or meaningless test text (e.g. "asdf", "test test")?', criteria: { true: 'Improper content, spam or nonsense test', false: 'Normal answers from a real person' } };
  return q;
}
const Q_AO_VIVO = perguntas();
const Q_FINAL = perguntas({ final: true });

function montarEstado(resp) {
  const respostas = {};
  for (const c of CAMPOS) respostas[c.rotulo] = resp[c.id] || '(still unanswered)';
  return {
    contexto: 'Lead capture form from a consultancy that delivers tailored AI projects for companies (B2B; projects from ~$20,000). The lead is filling it in right now: evaluate only what has been answered; the last answer may still be being typed.',
    respostas_do_lead: respostas,
  };
}

function limparRespostas(raw, { exigirTodas = false } = {}) {
  const src = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const out = {};
  for (const c of CAMPOS) {
    let v = src[c.id];
    if (v == null) continue;
    v = String(v).replace(/\s+/g, ' ').trim();
    if (!v) continue;
    if (c.tipo === 'opcoes') {
      if (!c.opcoes.includes(v)) throw new HttpError(400, `Invalid option in "${c.curto}".`);
    } else if (v.length > c.max) v = v.slice(0, c.max);
    out[c.id] = v;
  }
  if (exigirTodas) {
    const falta = CAMPOS.filter((c) => !out[c.id]);
    if (falta.length) throw new HttpError(400, `Missing answers: ${falta.map((c) => c.curto).join(', ')}.`);
  }
  return out;
}

const idOk = (s, n = 64) => typeof s === 'string' && /^[A-Za-z0-9_-]{6,64}$/.test(s) && s.length <= n;

function formatar(a) {
  const qp = a.qualificacao.probabilities || {};
  const bant = {};
  let somaBant = 0;
  for (const [id, label, , , curtos] of BANT) {
    const s = a[id] || {};
    const score = Math.max(0, Math.min(3, Number(s.score) || 0));
    const nivel = Math.max(0, Math.min(3, Math.round(score)));
    bant[id] = { label, score, nivel, texto: curtos[nivel], probabilidades: s.probabilities || {} };
    somaBant += score;
  }
  const ev = (qp.altamente_qualificado || 0) + 0.7 * (qp.qualificado || 0) + 0.35 * (qp.morno || 0);
  const lead_score = Math.round(100 * (0.6 * ev + 0.4 * (somaBant / 12)));
  return {
    qualificacao: { escolha: a.qualificacao.choice, label: QUALIF_LABEL[a.qualificacao.choice], confianca: a.qualificacao.confidence, probabilidades: qp },
    bant,
    compra_30_dias: a.compra_30_dias?.noul ?? 0,
    curioso: a.curioso_ou_estudante?.noul ?? 0,
    proximo_passo: { escolha: a.proximo_passo.choice, label: PROXIMO_LABEL[a.proximo_passo.choice], probabilidades: a.proximo_passo.probabilities || {} },
    area: { escolha: a.area.choice, label: AREA_LABEL[a.area.choice], probabilidades: a.area.probabilities || {} },
    lead_score,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Lead persistence (DATA_DIR, max 500, deletes > 7 days) and cost per submission
// ---------------------------------------------------------------------------------------------------------------
let leads = [];
try { const j = JSON.parse(fs.readFileSync(LEADS_FILE, 'utf8')); if (Array.isArray(j)) leads = j; } catch {}
function podar() {
  const corte = Date.now() - MAX_IDADE_MS;
  leads = leads.filter((l) => l && l.ts >= corte);
  if (leads.length > MAX_LEADS) leads = leads.slice(-MAX_LEADS);
}
podar();
let salvarTimer = null;
function salvar() {
  clearTimeout(salvarTimer);
  salvarTimer = setTimeout(() => {
    const tmp = LEADS_FILE + '.tmp';
    fs.writeFile(tmp, JSON.stringify(leads), (e) => { if (!e) fs.rename(tmp, LEADS_FILE, () => {}); });
  }, 300);
}
setInterval(() => { const n = leads.length; podar(); if (leads.length !== n) salvar(); }, 3600 * 1000).unref();

// accumulated cost per submission (run) — in memory only, with a cap
const runs = new Map();
function contarRun(run, r, nq) {
  if (!idOk(run)) return null;
  let x = runs.get(run);
  if (!x) {
    if (runs.size >= 5000) runs.delete(runs.keys().next().value);
    x = { chamadas: 0, custo: 0, decisoes: 0, at: Date.now() };
    runs.set(run, x);
  }
  x.chamadas++; x.custo += r.cost || 0; x.decisoes += nq; x.at = Date.now();
  return x;
}
setInterval(() => { const corte = Date.now() - 3 * 3600 * 1000; for (const [k, v] of runs) if (v.at < corte) runs.delete(k); }, 600000).unref();

function leadPublico(l, sessao) {
  return {
    id: l.id, ts: l.ts, meu: !!(sessao && l.sessao === sessao),
    nome_empresa: l.respostas.nome_empresa, cargo: l.respostas.cargo, porte: l.respostas.porte, orcamento: l.respostas.orcamento,
    prazo: l.respostas.prazo, processo: l.respostas.processo, custo: l.respostas.custo, decisao: l.respostas.decisao,
    qualificacao: l.qualificacao, bant: l.bant, compra_30_dias: l.compra_30_dias, curioso: l.curioso, area: l.area,
    proximo_passo: l.proximo_passo, lead_score: l.lead_score, evolucao: l.evolucao || [], etapa: l.etapa, reuniao: l.reuniao || null,
    chamadas: l.chamadas || 0, custo_total: l.custo_total || 0,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Presets for the video (typed letter by letter by the interface)
// ---------------------------------------------------------------------------------------------------------------
const PRESETS = [
  { id: 'ceo', rotulo: '👔 Decisive CEO', respostas: {
    nome_empresa: 'Carlos Mendes, Rota Sul Transport',
    cargo: 'CEO and co-founder',
    porte: '201–1,000',
    processo: 'Our hub gets 4,000 WhatsApp messages a day asking where the delivery is. That takes 18 support agents and response time goes past 2 hours. I want an AI agent that answers on its own by querying our tracking system.',
    custo: 'About $90,000 a month between salaries, overtime and customers who cancel the contract.',
    orcamento: 'From $50,000 to $150,000',
    prazo: 'As soon as possible: I want it running before Black Friday, in November.',
    decisao: 'I decide. I will only align with the CFO, who has already approved the budget.',
  } },
  { id: 'estudante', rotulo: '🎓 Curious student', respostas: {
    nome_empresa: 'Lucas, Business Administration student',
    cargo: 'Student, I have a part-time internship',
    porte: 'I do not have a company yet',
    processo: 'I wanted to understand how AI works inside to use it in my final paper on automation. I do not have a specific process yet.',
    custo: 'I cannot say, I do not have a company.',
    orcamento: 'No budget yet',
    prazo: 'No rush, I am just researching.',
    decisao: 'Nobody, it is just for me.',
  } },
  { id: 'gerente', rotulo: '🧾 Manager without budget', respostas: {
    nome_empresa: 'Patrícia Lima, Bom Preço Distributor',
    cargo: 'Administrative manager',
    porte: '51–200',
    processo: 'Manual invoice entry and bank reconciliation. Two people spend the day typing invoices into the ERP and checking the bank statement, and there is always an error left at month-end closing.',
    custo: 'I think about $15,000 a month for those two people.',
    orcamento: 'No budget yet',
    prazo: 'Maybe next year, it depends on the board.',
    decisao: 'The owner decides. I just take the idea to him.',
  } },
  { id: 'loja', rotulo: '🛍️ Shop owner', respostas: {
    nome_empresa: 'Fernanda Rocha, Flor de Lis Atelier',
    cargo: 'Shop owner',
    porte: '1–10',
    processo: 'I answer Instagram and WhatsApp messages asking about prices and order lead times by myself. I lose about 2 hours a day on it.',
    custo: 'I am not sure, maybe about $1,500 a month of my time.',
    orcamento: 'Up to $5,000',
    prazo: 'In the coming months, before Christmas.',
    decisao: 'Just me.',
  } },
];

// ---------------------------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------------------------
const app = createApp({ name: 'form', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/config', () => ({
  ok: true,
  campos: CAMPOS.map(({ rotulo, ...c }) => c),
  presets: PRESETS,
  labels: { qualificacao: QUALIF_LABEL, proximo_passo: PROXIMO_LABEL, area: AREA_LABEL, bant: Object.fromEntries(BANT.map(([id, label, , , curtos]) => [id, { label, niveis: curtos }])) },
  n_perguntas: Object.keys(Q_AO_VIVO).length,
}));

app.post('/api/avaliar', async ({ body, jev }) => {
  const resp = limparRespostas(body.respostas);
  if (!Object.keys(resp).length) throw new HttpError(400, 'Answer at least one question.');
  const r = await jev({ state: montarEstado(resp), questions: Q_AO_VIVO });
  const run = contarRun(body.run, r, Object.keys(Q_AO_VIVO).length);
  return {
    ok: true, ...formatar(r.answers),
    latency_ms: r.latency_ms, cost: r.cost, n_perguntas: Object.keys(Q_AO_VIVO).length, cached: r.cached,
    sessao_custo: run ? { chamadas: run.chamadas, custo: run.custo, decisoes: run.decisoes } : null,
    _jev: r.debug,
  };
}, { rate: 150 });

app.post('/api/enviar', async ({ body, jev }) => {
  const resp = limparRespostas(body.respostas, { exigirTodas: true });
  const sessao = idOk(body.sessao) ? body.sessao : null;
  const r = await jev({ state: montarEstado(resp), questions: Q_FINAL });
  const run = contarRun(body.run, r, Object.keys(Q_FINAL).length);
  const f = formatar(r.answers);
  const improprio = r.answers.improprio?.noul ?? 0;
  const evolucao = (Array.isArray(body.evolucao) ? body.evolucao : []).slice(0, CAMPOS.length - 1)
    .map((v) => Math.max(0, Math.min(1, Number(v) || 0)));
  evolucao.push(f.qualificacao.probabilidades.altamente_qualificado || 0);
  const lead = {
    id: crypto.randomBytes(6).toString('hex'), ts: Date.now(), sessao, respostas: resp,
    qualificacao: { escolha: f.qualificacao.escolha, label: f.qualificacao.label, p: f.qualificacao.probabilidades[f.qualificacao.escolha] || 0, probabilidades: f.qualificacao.probabilidades },
    bant: Object.fromEntries(Object.entries(f.bant).map(([k, v]) => [k, { score: +v.score.toFixed(2), nivel: v.nivel, texto: v.texto }])),
    compra_30_dias: f.compra_30_dias, curioso: f.curioso, area: f.area.escolha,
    proximo_passo: f.proximo_passo.escolha, lead_score: f.lead_score, evolucao,
    etapa: f.proximo_passo.escolha, reuniao: null, oculto: improprio >= 0.5,
    chamadas: run ? run.chamadas : 1, custo_total: run ? run.custo : r.cost || 0,
  };
  leads.push(lead); podar(); salvar();
  return {
    ok: true, ...f, improprio,
    lead: leadPublico(lead, sessao),
    latency_ms: r.latency_ms, cost: r.cost, n_perguntas: Object.keys(Q_FINAL).length, cached: r.cached,
    sessao_custo: run ? { chamadas: run.chamadas, custo: run.custo, decisoes: run.decisoes } : null,
    _jev: r.debug,
  };
}, { rate: 12 });

function acharMeuLead(body) {
  const lead = leads.find((l) => l.id === String(body.lead_id || ''));
  if (!lead) throw new HttpError(404, 'Lead not found (the demo deletes submissions older than 7 days).');
  if (!lead.sessao || lead.sessao !== body.sessao) throw new HttpError(403, 'This lead was submitted from another browser.');
  return lead;
}

const HORARIOS = ['09:00', '10:30', '14:00', '16:30'];
app.post('/api/reservar', ({ body }) => {
  const lead = acharMeuLead(body);
  const dia = String(body.dia || ''), hora = String(body.hora || '');
  if (!/^\d{4}-\d{2}-\d{2}$/.test(dia) || !HORARIOS.includes(hora)) throw new HttpError(400, 'Invalid time slot.');
  const t = Date.parse(dia + 'T12:00:00-03:00');
  if (!Number.isFinite(t) || t < Date.now() - 86400000 || t > Date.now() + 16 * 86400000) throw new HttpError(400, 'Pick a day within the next two weeks.');
  lead.reuniao = { dia, hora }; lead.etapa = 'reuniao_marcada'; salvar();
  return { ok: true, lead: leadPublico(lead, body.sessao) };
}, { rate: 20 });

const ACOES_FINAIS = { proposta: 'proposta_enviada', curso: 'curso_oferecido', material: 'material_enviado', encerrado: 'encerrado' };
app.post('/api/acao-final', ({ body }) => {
  const lead = acharMeuLead(body);
  const etapa = ACOES_FINAIS[String(body.acao || '')];
  if (!etapa) throw new HttpError(400, 'Invalid action.');
  lead.etapa = etapa; salvar();
  return { ok: true, lead: leadPublico(lead, body.sessao) };
}, { rate: 20 });

app.get('/api/leads', ({ query }) => {
  const sessao = idOk(query.sessao) ? query.sessao : null;
  const visiveis = leads.filter((l) => !l.oculto || (sessao && l.sessao === sessao));
  const ordenados = [...visiveis].sort((a, b) => (b.lead_score - a.lead_score) || (b.ts - a.ts));
  const dia = Date.now() - 86400000;
  const kpis = {
    total: visiveis.length,
    hoje: visiveis.filter((l) => l.ts >= dia).length,
    quentes: visiveis.filter((l) => l.qualificacao.escolha === 'altamente_qualificado').length,
    reunioes: visiveis.filter((l) => l.reuniao).length,
    custo_medio: visiveis.length ? visiveis.reduce((s, l) => s + (l.custo_total || 0), 0) / visiveis.length : 0,
    chamadas_medias: visiveis.length ? visiveis.reduce((s, l) => s + (l.chamadas || 0), 0) / visiveis.length : 0,
  };
  return { ok: true, kpis, leads: ordenados.slice(0, 120).map((l) => leadPublico(l, sessao)) };
});

app.start(+(process.env.PORT || 4102));
