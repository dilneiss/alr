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
const MAX_AGE_MS = 7 * 24 * 3600 * 1000;

// ---------------------------------------------------------------------------------------------------------------
// The form (the same definition feeds the interface and the state sent to Jev)
// ---------------------------------------------------------------------------------------------------------------
const FIELDS = [
  { id: 'name_and_company', short: 'Name', type: 'text', max: 120, label: 'name and company',
    title: 'To start: what is your name and your company name?',
    help: 'That way the expert already knows who they will be talking to.',
    placeholder: 'E.g.: Carla Souza, South Route Transport' },
  { id: 'role', short: 'Role', type: 'text', max: 100, label: 'role',
    title: 'What is your role?',
    help: 'Helps understand your part in the project.',
    placeholder: 'E.g.: Director of Operations',
    suggestions: ['CEO / owner', 'Director', 'Manager', 'Analyst', 'Student'] },
  { id: 'company_size', short: 'Size', type: 'options', label: 'company size (employees)',
    title: 'How many people work at the company?',
    help: 'Pick a range.',
    options: ['I do not have a company yet', '1–10', '11–50', '51–200', '201–1,000', 'More than 1,000'] },
  { id: 'process', short: 'Process', type: 'long', max: 1200, label: 'process you want to automate with AI',
    title: 'Which process do you want to automate with AI?',
    help: 'Describe what happens today: who does it, how long it takes, what goes wrong.',
    placeholder: 'E.g.: our team answers 300 quote requests a day on WhatsApp and it takes hours…' },
  { id: 'monthly_cost', short: 'Cost', type: 'text', max: 240, label: 'how much the problem costs per month',
    title: 'How much does this problem cost per month today?',
    help: 'An estimate is enough: team hours, rework, lost sales…',
    placeholder: 'E.g.: 3 full-time people, about $25,000 a month' },
  { id: 'budget', short: 'Budget', type: 'options', label: 'project budget',
    title: 'How much do you plan to invest in the project?',
    help: 'An approximate range, just to size the proposal.',
    options: ['No budget yet', 'Up to $5,000', 'From $5,000 to $20,000', 'From $20,000 to $50,000', 'From $50,000 to $150,000', 'Above $150,000'] },
  { id: 'timeline', short: 'Timeline', type: 'text', max: 200, label: 'timeline to have it running',
    title: 'When do you need this running?',
    help: 'Is there an important date or event on the way?',
    placeholder: 'E.g.: before Black Friday',
    suggestions: ['This month', 'Within 3 months', 'This half of the year', 'No rush, I am just researching'] },
  { id: 'decision', short: 'Decision', type: 'text', max: 240, label: 'who takes part in the decision',
    title: 'Who else takes part in the decision?',
    help: 'Partners, board, finance, IT…',
    placeholder: 'E.g.: I decide together with our CFO',
    suggestions: ['Just me', 'Me and my partner', 'I need to take it to the board', 'I am not the one who decides'] },
];

// ---------------------------------------------------------------------------------------------------------------
// Questions to Jev — the criteria ARE the commercial policy
// ---------------------------------------------------------------------------------------------------------------
const QUALIFICATION = {
  highly_qualified: 'Hot lead: a real company with a concrete, expensive process to automate, a budget that fits a tailored project (above $20,000), the respondent decides or decides together, and wants to start within 3 months',
  qualified: 'Good lead with one weak point: real company and concrete need, but uncertain or mid-size budget, a longer timeline, or depends on other people to decide',
  warm: 'Real interest but immature: vague or poorly defined need, no budget or no timeline; needs to mature before a sales conversation',
  disqualified: 'Not a buyer: student, curious onlooker, person without a company, out-of-scope request, test answers or nonsense',
};
const QUALIFICATION_LABEL = { highly_qualified: 'Highly qualified', qualified: 'Qualified', warm: 'Warm', disqualified: 'Disqualified' };

const NEXT_STEP = {
  book_expert_meeting: 'Book a meeting with an expert: hot lead from a mid-size or large company, clear and expensive pain, budget and decision maker present, wants to start soon',
  send_express_proposal: 'Send an express proposal by email: good lead with a clear need and a simple scope or a mid-size budget; a ready proposal closes it without a meeting',
  offer_online_course: 'Offer the online course: very small company, freelancer or low budget (up to ~$5,000) who can learn to do it alone with AI',
  nurture_with_content: 'Nurture with content: real but immature interest, no budget now, a distant timeline or the need to convince the board; talk again later',
  politely_decline: 'Politely discard: not a customer — student, curious onlooker without a company, out-of-scope request, test or nonsense answers',
};
const NEXT_STEP_LABEL = {
  book_expert_meeting: 'Book a meeting with an expert', send_express_proposal: 'Send an express proposal',
  offer_online_course: 'Offer the online course', nurture_with_content: 'Nurture with content', politely_decline: 'Politely discard',
};

const AREAS = {
  support: 'Customer support: call center, WhatsApp, help desk, questions and order status',
  sales: 'Sales: prospecting, lead qualification, quotes, CRM and commercial follow-up',
  marketing: 'Marketing: content, social media, ads and email marketing',
  finance: 'Finance and back office: invoices, bank reconciliation, accounts payable and receivable, collections',
  operations: 'Operations and logistics: inventory, orders, deliveries, production and scheduling',
  hr: 'HR and people: recruiting, resume screening, onboarding and payroll',
  data_it: 'Data and IT: reports, dashboards, internal documents and integrations between systems',
  undefined: 'No process defined yet: just curiosity, study or learning',
};
const AREA_LABEL = { support: 'Support', sales: 'Sales', marketing: 'Marketing', finance: 'Finance', operations: 'Operations', hr: 'HR', data_it: 'Data & IT', undefined: 'Undefined' };

// BANT: [id, label, instruction, 4 levels (0–3), short level labels]
const BANT = [
  ['budget', 'Budget', 'How much budget does this lead have available to hire an AI implementation project?', [
    'No budget: no funds, does not know, has not answered yet, or is an individual/student',
    'Small or uncertain: up to $5,000, "it depends", or will still ask someone for funds',
    'Reasonable: between $5,000 and $50,000, with a clear willingness to invest',
    'High and available: above $50,000, budget already approved or reserved',
  ], ['no budget', 'uncertain', 'reasonable', 'high']],
  ['authority', 'Authority', 'How much decision power over this hiring does the person answering have?', [
    'None: student, intern, curious onlooker, or the role is not known yet',
    'Influencer: takes the idea to someone else who decides (analyst, manager without authority)',
    'Decides together: director or manager who approves with a partner, CFO or board',
    'Final decision maker: owner, CEO or partner who signs the contract',
  ], ['none', 'influences', 'decides together', 'decision maker']],
  ['need', 'Need', 'How concrete and expensive is the pain this lead wants to solve with AI?', [
    'None: just curiosity, study, or has not described any process yet',
    'Vague: generic idea ("use AI"), with no defined process or impact',
    'Clear: specific process described, with moderate impact',
    'Critical: specific process with high volume and a relevant monthly cost (tens of thousands of dollars) or customer loss',
  ], ['none', 'vague', 'clear', 'critical']],
  ['urgency', 'Urgency', 'How urgent is the timeline for the project to be running?', [
    'No timeline: just researching, "one day", or has not said yet',
    'Long: more than 6 months, next year, or depends on approvals',
    'Medium: in the next 2 to 6 months',
    'Urgent: must be running within 60 days or has a defined date/event',
  ], ['no timeline', 'long', 'medium', 'urgent']],
];

function questions({ final = false } = {}) {
  const q = {
    qualification: { type: 'choice', instructions: 'How well is this B2B lead qualified to hire a tailored AI implementation project, considering only what has been answered so far?', criteria: QUALIFICATION },
    buy_in_30_days: { type: 'noul', instructions: 'Will this lead close a tailored AI implementation project within the next 30 days?', criteria: { true: 'Will hire within 30 days: real company, expensive pain, budget, decision maker and urgency', false: 'Will not hire within 30 days' } },
    curious_or_student: { type: 'noul', instructions: 'Is the person answering a student, curious onlooker, researcher or someone without a company and without real intent to hire?', criteria: { true: 'Student, curious onlooker or no company', false: 'Professional from a real company evaluating a hire' } },
    next_step: { type: 'choice', instructions: 'What should be the next commercial step with this lead?', criteria: NEXT_STEP },
    area: { type: 'choice', instructions: 'In which area of the company is the process the lead wants to automate?', criteria: AREAS },
  };
  for (const [id, , instruction, levels] of BANT) q[id] = { type: 'score', instructions: instruction, criteria: levels };
  if (final) q.improper = { type: 'noul', instructions: 'Do the answers contain insults, sexual content, hate speech, spam or meaningless test text (e.g. "asdf", "test test")?', criteria: { true: 'Improper content, spam or nonsense test', false: 'Normal answers from a real person' } };
  return q;
}
const LIVE_QUESTIONS = questions();
const FINAL_QUESTIONS = questions({ final: true });

function buildState(resp) {
  const leadAnswers = {};
  for (const field of FIELDS) leadAnswers[field.label] = resp[field.id] || '(still unanswered)';
  return {
    context: 'Lead capture form from a consultancy that delivers tailored AI projects for companies (B2B; projects from ~$20,000). The lead is filling it in right now: evaluate only what has been answered; the last answer may still be being typed.',
    lead_answers: leadAnswers,
  };
}

function cleanAnswers(raw, { requireAll = false } = {}) {
  const src = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const out = {};
  for (const field of FIELDS) {
    let value = src[field.id];
    if (value == null) continue;
    value = String(value).replace(/\s+/g, ' ').trim();
    if (!value) continue;
    if (field.type === 'options') {
      if (!field.options.includes(value)) throw new HttpError(400, `Invalid option in "${field.short}".`);
    } else if (value.length > field.max) value = value.slice(0, field.max);
    out[field.id] = value;
  }
  if (requireAll) {
    const missing = FIELDS.filter((field) => !out[field.id]);
    if (missing.length) throw new HttpError(400, `Missing answers: ${missing.map((field) => field.short).join(', ')}.`);
  }
  return out;
}

const idOk = (value, max = 64) => typeof value === 'string' && /^[A-Za-z0-9_-]{6,64}$/.test(value) && value.length <= max;

function formatResult(answers) {
  const qp = answers.qualification.probabilities || {};
  const bant = {};
  let bantSum = 0;
  for (const [id, label, , , shortLevels] of BANT) {
    const scoreEntry = answers[id] || {};
    const score = Math.max(0, Math.min(3, Number(scoreEntry.score) || 0));
    const level = Math.max(0, Math.min(3, Math.round(score)));
    bant[id] = { label, score, level, text: shortLevels[level], probabilities: scoreEntry.probabilities || {} };
    bantSum += score;
  }
  const expected = (qp.highly_qualified || 0) + 0.7 * (qp.qualified || 0) + 0.35 * (qp.warm || 0);
  const leadScore = Math.round(100 * (0.6 * expected + 0.4 * (bantSum / 12)));
  return {
    qualification: { choice: answers.qualification.choice, label: QUALIFICATION_LABEL[answers.qualification.choice], confidence: answers.qualification.confidence, probabilities: qp },
    bant,
    buy_in_30_days: answers.buy_in_30_days?.noul ?? 0,
    curious: answers.curious_or_student?.noul ?? 0,
    next_step: { choice: answers.next_step.choice, label: NEXT_STEP_LABEL[answers.next_step.choice], probabilities: answers.next_step.probabilities || {} },
    area: { choice: answers.area.choice, label: AREA_LABEL[answers.area.choice], probabilities: answers.area.probabilities || {} },
    lead_score: leadScore,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Lead persistence (DATA_DIR, max 500, deletes > 7 days) and cost per submission
// ---------------------------------------------------------------------------------------------------------------
let leads = [];
try { const parsed = JSON.parse(fs.readFileSync(LEADS_FILE, 'utf8')); if (Array.isArray(parsed)) leads = parsed; } catch {}
function pruneLeads() {
  const cutoff = Date.now() - MAX_AGE_MS;
  leads = leads.filter((lead) => lead && lead.ts >= cutoff);
  if (leads.length > MAX_LEADS) leads = leads.slice(-MAX_LEADS);
}
pruneLeads();
let saveTimer = null;
function saveLeads() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    const tmp = LEADS_FILE + '.tmp';
    fs.writeFile(tmp, JSON.stringify(leads), (error) => { if (!error) fs.rename(tmp, LEADS_FILE, () => {}); });
  }, 300);
}
setInterval(() => { const count = leads.length; pruneLeads(); if (leads.length !== count) saveLeads(); }, 3600 * 1000).unref();

// accumulated cost per submission (run) — in memory only, with a cap
const runs = new Map();
function countRun(run, r, questionCount) {
  if (!idOk(run)) return null;
  let entry = runs.get(run);
  if (!entry) {
    if (runs.size >= 5000) runs.delete(runs.keys().next().value);
    entry = { calls: 0, cost: 0, decisions: 0, at: Date.now() };
    runs.set(run, entry);
  }
  entry.calls++; entry.cost += r.cost || 0; entry.decisions += questionCount; entry.at = Date.now();
  return entry;
}
setInterval(() => { const cutoff = Date.now() - 3 * 3600 * 1000; for (const [key, entry] of runs) if (entry.at < cutoff) runs.delete(key); }, 600000).unref();

function publicLead(lead, session) {
  return {
    id: lead.id, ts: lead.ts, mine: !!(session && lead.session === session),
    name_and_company: lead.answers.name_and_company, role: lead.answers.role, company_size: lead.answers.company_size, budget: lead.answers.budget,
    timeline: lead.answers.timeline, process: lead.answers.process, monthly_cost: lead.answers.monthly_cost, decision: lead.answers.decision,
    qualification: lead.qualification, bant: lead.bant, buy_in_30_days: lead.buy_in_30_days, curious: lead.curious, area: lead.area,
    next_step: lead.next_step, lead_score: lead.lead_score, evolution: lead.evolution || [], stage: lead.stage, meeting: lead.meeting || null,
    calls: lead.calls || 0, total_cost: lead.total_cost || 0,
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Presets for the video (typed letter by letter by the interface)
// ---------------------------------------------------------------------------------------------------------------
const PRESETS = [
  { id: 'ceo', label: '👔 Decisive CEO', answers: {
    name_and_company: 'Carlos Mendes, South Route Transport',
    role: 'CEO and co-founder',
    company_size: '201–1,000',
    process: 'Our hub gets 4,000 WhatsApp messages a day asking where the delivery is. That takes 18 support agents and response time goes past 2 hours. I want an AI agent that answers on its own by querying our tracking system.',
    monthly_cost: 'About $90,000 a month between salaries, overtime and customers who cancel the contract.',
    budget: 'From $50,000 to $150,000',
    timeline: 'As soon as possible: I want it running before Black Friday, in November.',
    decision: 'I decide. I will only align with the CFO, who has already approved the budget.',
  } },
  { id: 'student', label: '🎓 Curious student', answers: {
    name_and_company: 'Lucas, Business Administration student',
    role: 'Student, I have a part-time internship',
    company_size: 'I do not have a company yet',
    process: 'I wanted to understand how AI works inside to use it in my final paper on automation. I do not have a specific process yet.',
    monthly_cost: 'I cannot say, I do not have a company.',
    budget: 'No budget yet',
    timeline: 'No rush, I am just researching.',
    decision: 'Nobody, it is just for me.',
  } },
  { id: 'manager', label: '🧾 Manager without budget', answers: {
    name_and_company: 'Patricia Lima, Good Price Distributor',
    role: 'Administrative manager',
    company_size: '51–200',
    process: 'Manual invoice entry and bank reconciliation. Two people spend the day typing invoices into the ERP and checking the bank statement, and there is always an error left at month-end closing.',
    monthly_cost: 'I think about $15,000 a month for those two people.',
    budget: 'No budget yet',
    timeline: 'Maybe next year, it depends on the board.',
    decision: 'The owner decides. I just take the idea to him.',
  } },
  { id: 'shop_owner', label: '🛍️ Shop owner', answers: {
    name_and_company: 'Fernanda Rocha, Lily Atelier',
    role: 'Shop owner',
    company_size: '1–10',
    process: 'I answer Instagram and WhatsApp messages asking about prices and order lead times by myself. I lose about 2 hours a day on it.',
    monthly_cost: 'I am not sure, maybe about $1,500 a month of my time.',
    budget: 'Up to $5,000',
    timeline: 'In the coming months, before Christmas.',
    decision: 'Just me.',
  } },
];

// ---------------------------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------------------------
const app = createApp({ name: 'form', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/config', () => ({
  ok: true,
  fields: FIELDS.map(({ label, ...field }) => field),
  presets: PRESETS,
  labels: { qualification: QUALIFICATION_LABEL, next_step: NEXT_STEP_LABEL, area: AREA_LABEL, bant: Object.fromEntries(BANT.map(([id, label, , , shortLevels]) => [id, { label, levels: shortLevels }])) },
  question_count: Object.keys(LIVE_QUESTIONS).length,
}));

app.post('/api/evaluate', async ({ body, jev }) => {
  const resp = cleanAnswers(body.answers);
  if (!Object.keys(resp).length) throw new HttpError(400, 'Answer at least one question.');
  const r = await jev({ state: buildState(resp), questions: LIVE_QUESTIONS });
  const run = countRun(body.run, r, Object.keys(LIVE_QUESTIONS).length);
  return {
    ok: true, ...formatResult(r.answers),
    latency_ms: r.latency_ms, cost: r.cost, question_count: Object.keys(LIVE_QUESTIONS).length, cached: r.cached,
    session_cost: run ? { calls: run.calls, cost: run.cost, decisions: run.decisions } : null,
    _jev: r.debug,
  };
}, { rate: 150 });

app.post('/api/send', async ({ body, jev }) => {
  const resp = cleanAnswers(body.answers, { requireAll: true });
  const session = idOk(body.session) ? body.session : null;
  const r = await jev({ state: buildState(resp), questions: FINAL_QUESTIONS });
  const run = countRun(body.run, r, Object.keys(FINAL_QUESTIONS).length);
  const formatted = formatResult(r.answers);
  const improper = r.answers.improper?.noul ?? 0;
  const evolution = (Array.isArray(body.evolution) ? body.evolution : []).slice(0, FIELDS.length - 1)
    .map((value) => Math.max(0, Math.min(1, Number(value) || 0)));
  evolution.push(formatted.qualification.probabilities.highly_qualified || 0);
  const lead = {
    id: crypto.randomBytes(6).toString('hex'), ts: Date.now(), session, answers: resp,
    qualification: { choice: formatted.qualification.choice, label: formatted.qualification.label, p: formatted.qualification.probabilities[formatted.qualification.choice] || 0, probabilities: formatted.qualification.probabilities },
    bant: Object.fromEntries(Object.entries(formatted.bant).map(([key, value]) => [key, { score: +value.score.toFixed(2), level: value.level, text: value.text }])),
    buy_in_30_days: formatted.buy_in_30_days, curious: formatted.curious, area: formatted.area.choice,
    next_step: formatted.next_step.choice, lead_score: formatted.lead_score, evolution,
    stage: formatted.next_step.choice, meeting: null, hidden: improper >= 0.5,
    calls: run ? run.calls : 1, total_cost: run ? run.cost : r.cost || 0,
  };
  leads.push(lead); pruneLeads(); saveLeads();
  return {
    ok: true, ...formatted, improper,
    lead: publicLead(lead, session),
    latency_ms: r.latency_ms, cost: r.cost, question_count: Object.keys(FINAL_QUESTIONS).length, cached: r.cached,
    session_cost: run ? { calls: run.calls, cost: run.cost, decisions: run.decisions } : null,
    _jev: r.debug,
  };
}, { rate: 12 });

function findMyLead(body) {
  const lead = leads.find((entry) => entry.id === String(body.lead_id || ''));
  if (!lead) throw new HttpError(404, 'Lead not found (the demo deletes submissions older than 7 days).');
  if (!lead.session || lead.session !== body.session) throw new HttpError(403, 'This lead was submitted from another browser.');
  return lead;
}

const TIME_SLOTS = ['09:00', '10:30', '14:00', '16:30'];
app.post('/api/reserve', ({ body }) => {
  const lead = findMyLead(body);
  const day = String(body.day || ''), hour = String(body.hour || '');
  if (!/^\d{4}-\d{2}-\d{2}$/.test(day) || !TIME_SLOTS.includes(hour)) throw new HttpError(400, 'Invalid time slot.');
  const t = Date.parse(day + 'T12:00:00-03:00');
  if (!Number.isFinite(t) || t < Date.now() - 86400000 || t > Date.now() + 16 * 86400000) throw new HttpError(400, 'Pick a day within the next two weeks.');
  lead.meeting = { day, hour }; lead.stage = 'meeting_booked'; saveLeads();
  return { ok: true, lead: publicLead(lead, body.session) };
}, { rate: 20 });

const FINAL_ACTIONS = { proposal: 'proposal_sent', course: 'course_offered', material: 'material_sent', closed: 'closed' };
app.post('/api/final-action', ({ body }) => {
  const lead = findMyLead(body);
  const stage = FINAL_ACTIONS[String(body.action || '')];
  if (!stage) throw new HttpError(400, 'Invalid action.');
  lead.stage = stage; saveLeads();
  return { ok: true, lead: publicLead(lead, body.session) };
}, { rate: 20 });

app.get('/api/leads', ({ query }) => {
  const session = idOk(query.session) ? query.session : null;
  const visible = leads.filter((lead) => !lead.hidden || (session && lead.session === session));
  const ordered = [...visible].sort((a, b) => (b.lead_score - a.lead_score) || (b.ts - a.ts));
  const day = Date.now() - 86400000;
  const kpis = {
    total: visible.length,
    today: visible.filter((lead) => lead.ts >= day).length,
    hot: visible.filter((lead) => lead.qualification.choice === 'highly_qualified').length,
    meetings: visible.filter((lead) => lead.meeting).length,
    average_cost: visible.length ? visible.reduce((sum, lead) => sum + (lead.total_cost || 0), 0) / visible.length : 0,
    average_calls: visible.length ? visible.reduce((sum, lead) => sum + (lead.calls || 0), 0) / visible.length : 0,
  };
  return { ok: true, kpis, leads: ordered.slice(0, 120).map((lead) => publicLead(lead, session)) };
});

app.start(+(process.env.PORT || 4102));
