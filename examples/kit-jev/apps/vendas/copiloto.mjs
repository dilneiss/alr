// Sales Copilot policy: Jev reads the conversation (recent turns + the customer's current turn) and selects/estimates.
// Every text shown to the salesperson (titles, suggested lines, tips) is written here — Jev only picks which one to use.
import { top } from '../../shared/server/kit.mjs';

export const PRODUTO = 'Atendix — AI assistant for WhatsApp that answers customers 24 hours a day, understands audio and books appointments on its own. ' +
  'Pro plan R$ 1,490/month (annual: R$ 1,190/month). Free 14-day pilot, 3-day setup by the Atendix team and a 30-day guarantee.';

export const OBJECOES = {
  nenhuma: { label: 'No objection', icone: '✅', cor: '#34d399',
    criterio: 'No objection in this turn: the customer agrees, greets, asks questions (including about price, timing or terms), describes their situation or shows interest' },
  preco: { label: 'Price', icone: '💸', cor: '#f87171',
    criterio: 'Price: thinks it is expensive, compares with a lower amount, says it does not fit the budget or asks for a discount (merely asking the price is not an objection)' },
  tempo_prioridade: { label: 'Time / priority', icone: '⏱️', cor: '#fb923c',
    criterio: 'Time or priority: says they have no time, are in a hurry, busy, or that this is not a priority' },
  confianca_no_resultado: { label: 'Trust in the result', icone: '🤨', cor: '#fbbf24',
    criterio: 'Trust in the result: doubts it works, distrusts the numbers or has been let down by similar tools before' },
  precisa_consultar_socio: { label: 'Needs to check with partner', icone: '👥', cor: '#a78bfa',
    criterio: 'Needs to check with someone: a partner, boss, board or another person decides or must approve' },
  ja_usa_concorrente: { label: 'Already uses a competitor', icone: '🥊', cor: '#f472b6',
    criterio: 'Already uses a competitor: already has another tool, system or vendor that does this' },
  nao_entendeu_valor: { label: 'Does not see the value', icone: '❓', cor: '#60a5fa',
    criterio: 'Does not see the value: does not understand what it is for, thinks they do not need it or confuses the product' },
  momento_ruim: { label: 'Bad timing', icone: '📅', cor: '#22d3ee',
    criterio: 'Bad timing: says now is not the moment, asks to talk later or mentions a change, crisis, works or an overloaded team' },
};

export const ESTAGIOS = {
  abertura: { label: 'Opening', criterio: 'Opening: greetings, introduction and expectations about the conversation' },
  descoberta: { label: 'Discovery', criterio: 'Discovery: the salesperson asks and the customer explains how things work today, their pain points and numbers' },
  apresentacao: { label: 'Presentation', criterio: 'Presentation: the salesperson shows the solution, features, cases and how it solves the pain point' },
  negociacao: { label: 'Negotiation', criterio: 'Negotiation: they discuss price, terms, plan, objections, pilot, guarantee or who decides' },
  fechamento: { label: 'Closing', criterio: 'Closing: the customer accepts, agrees on a start date, asks for a contract or confirms a concrete next step with a date' },
};
export const ORDEM_ESTAGIOS = Object.keys(ESTAGIOS);

export const SENTIMENTO = [
  { label: 'Very negative', criterio: 'Very negative: angry, hostile or determined not to buy' },
  { label: 'Negative', criterio: 'Negative: suspicious, annoyed or resistant' },
  { label: 'Neutral', criterio: 'Neutral: objective, with no clear emotion' },
  { label: 'Positive', criterio: 'Positive: interested, receptive, asking questions' },
  { label: 'Very positive', criterio: 'Very positive: excited, convinced, ready to start' },
];

// Battlecards: what the salesperson should do/say right now.
export const CARDS = {
  roi_30_dias: { icone: '💸', titulo: 'Show the 30-day ROI',
    criterio: 'Customer thinks it is expensive but sees value: show the return calculation (ROI) over 30 days',
    frase: 'Let us do the math together: if Atendix recovers just 10 customers a month who are lost after hours today, it pays for itself. How many contacts do you lose at night and on weekends?',
    dica: 'Use the numbers the customer gave you.' },
  parcelamento: { icone: '💳', titulo: 'Offer the annual plan',
    criterio: 'The problem is fitting the budget or cash flow now: offer the cheaper annual plan or installments',
    frase: 'On the annual plan the price drops to R$ 1,190 a month, and you start by paying only the first installment. That fits the quarter cash flow.',
    dica: 'Move the conversation from "price" to "cash flow".' },
  case_parecido: { icone: '🏆', titulo: 'Tell a similar case',
    criterio: 'Customer wants proof or a real example, or is somewhere between curious and skeptical: tell a similar customer case with numbers',
    frase: 'A 4-location chain was just like you. In 60 days, 38% of bookings started coming from WhatsApp outside business hours. Can I send you the case study?',
    dica: 'A case from the same industry and size is more convincing.' },
  quem_mais_decide: { icone: '👥', titulo: 'Map the other decision-makers',
    criterio: 'Someone else decides or must approve (partner, boss, board): find out who decides and set up a conversation with that person',
    frase: 'That makes total sense. Besides your partner, does anyone else take part in the decision? How about we book 20 minutes with them this week so I can answer their questions directly?',
    dica: 'Do not let the customer "sell for you" to the partner.' },
  piloto_14_dias: { icone: '🧪', titulo: 'Propose the 14-day pilot',
    criterio: 'Customer is skeptical, doubts the result or fears making the same mistake again: propose a free 14-day pilot',
    frase: 'How about trying it with no commitment? We put Atendix in one location for 14 days, free of charge. If bookings do not increase, you pay nothing.',
    dica: 'Take the risk off the table: let the customer decide with their own data.' },
  tabela_concorrente: { icone: '📊', titulo: 'Compare with the competitor',
    criterio: 'Customer already uses a competing tool: compare side by side and show the main difference',
    frase: 'Can I show you side by side? The main difference is that Atendix holds a free conversation, understands audio and books on its own, with no option menus. And migration is handled by us.',
    dica: 'Never badmouth the competitor; show the difference.' },
  garantia: { icone: '🛡️', titulo: 'Reinforce the 30-day guarantee',
    criterio: 'Customer fears the risk of commitment or contract: reinforce the 30-day guarantee',
    frase: 'And you have a 30-day guarantee: if you do not like it, we refund 100%. All the risk stays with us.',
    dica: 'Guarantees work best after the value is clear.' },
  pergunta_aberta: { icone: '❓', titulo: 'Ask an open question',
    criterio: 'Start of the conversation, vague customer or missing information about their situation: ask an open discovery question',
    frase: 'Tell me: today, what happens to a message that arrives on WhatsApp at ten at night?',
    dica: 'Whoever asks leads. Let the customer talk 70% of the time.' },
  conectar_dor: { icone: '🔗', titulo: 'Connect the pain to the solution',
    criterio: 'Customer just described a pain point, a problem or a number from their operation: connect that pain to the solution',
    frase: 'What you said about losing customers after hours is exactly what Atendix solves: it answers right away, clears up doubts and books the appointment.',
    dica: 'Repeat the customer\'s words, not the brochure\'s.' },
  resumir_valor: { icone: '🎯', titulo: 'Summarize the value in one sentence',
    criterio: 'Customer does not see what it is for, thinks they do not need it or confuses the product: summarize the value in one sentence',
    frase: 'In short: Atendix answers your customers in seconds, 24 hours a day, and books the appointment right away. You stop losing customers to whoever answers first.',
    dica: 'One sentence, one benefit, no jargon.' },
  urgencia_real: { icone: '⏳', titulo: 'Show the cost of waiting',
    criterio: 'Customer says now is not the moment or wants to postpone: show the real cost of waiting',
    frase: 'I understand. Just to put it in perspective: every month without answering at night means dozens of customers who close with whoever answered first. Waiting three months costs more than the system itself.',
    dica: 'Urgency with the customer\'s own numbers, never pressure.' },
  validar_e_ouvir: { icone: '🤝', titulo: 'Validate and let the customer talk',
    criterio: 'Customer is annoyed, in a hurry, impatient or uncomfortable with the call: validate their feeling, respect their time and let them talk',
    frase: 'That makes sense. I promise to be brief: tell me in one sentence what bothers you most about support today, and I will tell you in two minutes whether we can solve it or not.',
    dica: 'Respecting the customer\'s time builds trust.' },
  fechamento_direto: { icone: '✅', titulo: 'Go for the close',
    criterio: 'Customer gives clear buying signals (asks how to start, wants a contract, a start date or accepts the proposal): go for the close',
    frase: 'From what you told me, it makes sense to start now. Can I send you the contract so we begin setup on Monday?',
    dica: 'Do not debate a buying signal: close and agree on the date.' },
  proximo_passo_agenda: { icone: '📅', titulo: 'Book the next step',
    criterio: 'The conversation is going well or the customer agreed to move forward, but the final decision depends on another meeting: set a concrete next step with a date',
    frase: 'Let us lock it in: Thursday at 10 a.m. I show you the pilot configured with your data. Works for you?',
    dica: 'Leave the call with a date and time, never with "we will be in touch".' },
};

function mapObj(o, f) { return Object.fromEntries(Object.entries(o).map(([k, v]) => [k, f(v, k)])); }

export const QUESTIONS = {
  objecao: { type: 'choice', instructions: 'What objection does the customer raise in the CURRENT TURN? Use the history only as context; if the current turn has no objection, choose none.', criteria: mapObj(OBJECOES, (o) => o.criterio) },
  sinal_compra: { type: 'noul', instructions: 'Does the customer\'s current turn show a buying signal (asks how to start, timeline, contract, payment method, accepts the proposal or shows enthusiasm to move forward)?',
    criteria: { true: 'Shows a buying signal', false: 'Does not show a buying signal' } },
  sentimento: { type: 'score', instructions: 'What is the customer\'s feeling about the purchase in this turn?', criteria: SENTIMENTO.map((s) => s.criterio) },
  estagio: { type: 'choice', instructions: 'What stage is the sales conversation in right now, considering the history and the current turn?', criteria: mapObj(ESTAGIOS, (e) => e.criterio) },
  proximo_passo: { type: 'choice', instructions: 'What should the salesperson do NOW, right after this customer turn, to move the sale forward?', criteria: mapObj(CARDS, (c) => c.criterio) },
  risco_perder: { type: 'noul', instructions: 'At this point in the conversation, is there a real risk of losing this sale?',
    criteria: { true: 'There is a real risk of losing the sale now', false: 'The sale is not at risk now' } },
  chance_fechar: { type: 'noul', instructions: 'Considering the whole conversation so far, will the customer close the deal (accept the proposal or start the pilot) by the end of this call?',
    criteria: { true: 'Will close or start the pilot', false: 'Will not close on this call' } },
};
export const N_PERGUNTAS = Object.keys(QUESTIONS).length;

export const LIMITES = { fala: 600, historico: 6, falaMin: 2 };

// historico: [{quem:'vendedor'|'cliente', fala}] (already limited to the last N turns); fala: customer's current turn. i18n-exempt: internal policy schema
export function buildState(historico, fala, parcial) {
  const st = {
    ligacao: 'B2B sales call. Product: ' + PRODUTO,
    historico_recente: historico.map((h) => ({ quem: h.quem === 'vendedor' ? 'Salesperson' : 'Customer', fala: h.fala })),
    fala_atual_do_cliente: fala,
  };
  if (parcial) st.observacao = 'The customer is still talking: the current turn may be incomplete.';
  return st;
}

const round = (v, d = 4) => Math.round(v * 10 ** d) / 10 ** d;
const roundProbs = (o) => mapObj(o || {}, (v) => round(v));

export function interpretar(a) {
  const ob = a.objecao, es = a.estagio, pp = a.proximo_passo;
  const sNivel = Math.max(0, Math.min(4, Math.round(a.sentimento.score)));
  const pOb = ob.probabilities?.[ob.choice] ?? ob.confidence ?? 0;
  const card = CARDS[pp.choice] ? pp.choice : top(pp.probabilities)[0]?.[0];
  return {
    objecao: {
      escolha: ob.choice, label: OBJECOES[ob.choice]?.label || ob.choice, icone: OBJECOES[ob.choice]?.icone || '❔',
      p: round(pOb), detectada: ob.choice !== 'nenhuma' && pOb >= 0.5, probabilidades: roundProbs(ob.probabilities),
    },
    sinal_compra: round(a.sinal_compra?.noul ?? 0),
    sentimento: { score: round(a.sentimento.score, 3), nivel: sNivel, label: SENTIMENTO[sNivel].label, probabilidades: roundProbs(a.sentimento.probabilities) },
    estagio: { escolha: es.choice, label: ESTAGIOS[es.choice]?.label || es.choice, idx: Math.max(0, ORDEM_ESTAGIOS.indexOf(es.choice)), p: round(es.probabilities?.[es.choice] ?? 0), probabilidades: roundProbs(es.probabilities) },
    proximo_passo: {
      escolha: card, ...pick(CARDS[card]), confianca: round(pp.probabilities?.[card] ?? pp.confidence ?? 0),
      ranking: top(pp.probabilities).slice(0, 3).map(([id, p]) => ({ id, titulo: CARDS[id]?.titulo || id, icone: CARDS[id]?.icone || '💡', p: round(p) })),
    },
    risco_perder: round(a.risco_perder?.noul ?? 0),
    chance_fechar: round(a.chance_fechar?.noul ?? 0),
  };
}
function pick(c) { return c ? { icone: c.icone, titulo: c.titulo, frase: c.frase, dica: c.dica } : {}; }

export function normalizarHistorico(h) {
  if (!Array.isArray(h)) return [];
  return h.slice(-LIMITES.historico).map((x) => ({
    quem: x && x.quem === 'vendedor' ? 'vendedor' : 'cliente', // i18n-exempt: internal policy speaker ids
    fala: String((x && x.fala) || '').replace(/\s+/g, ' ').trim().slice(0, LIMITES.fala),
  })).filter((x) => x.fala);
}

// Deterministic sales policy. ALR still evaluates every turn; this layer corrects
// the interpretation of objections, buying signals and next steps.
const vfold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const vhas = (t, ws) => ws.some((w) => t.includes(w));
function vdist(keys, chosen, p = 0.86) {
  const rest = Number(((1 - p) / Math.max(1, keys.length - 1)).toFixed(3));
  const out = {};
  for (const k of keys) out[k] = k === chosen ? p : rest;
  return out;
}
export function decidirLocal(historico, fala, parcial = false) {
  const top = vfold(fala);
  const all = vfold([...historico.map((h) => h.fala), fala].join(' '));
  const price = vhas(top, ['caro', 'carissimo', 'muito alto', 'nao cabe', 'sem verba', 'sem orcamento', 'apertado', 'desconto', 'mais barato', 'expensive', 'too much', 'cannot afford', 'can\'t afford', 'over budget', 'cheaper', 'discount', 'price is high']); // i18n-exempt: Portuguese keyword/input data
  const timing = vhas(top, ['agora nao', 'mais pra frente', 'mais para frente', 'depois', 'sem tempo', 'correria', 'ocupado', 'sobrecarregad', 'crise', 'nao e prioridade', 'vou pensar', 'not now', 'later', 'no time', 'busy', 'overload', 'not a priority', 'think about it']); // i18n-exempt: Portuguese keyword/input data
  const trust = vhas(top, ['nao acredito', 'funciona mesmo', 'duvida', 'medo', 'nao confio', 'confiar', 'promessa', 'numeros', 'ja tentei', 'nao deu certo', 'does it really work', 'not sure it works', 'distrust', 'burned before', 'scam']); // i18n-exempt: Portuguese keyword/input data
  const partner = vhas(top, ['socio', 'esposa', 'marido', 'chefe', 'diretoria', 'gerente', 'preciso aprovar', 'consultar', 'outra pessoa decide', 'partner', 'boss', 'director', 'approve', 'check with']);
  const competitor = vhas(top, ['ja uso', 'usamos', 'ja tenho', 'concorrente', 'outro sistema', 'ferramenta parecida', 'already use', 'we use', 'competitor', 'another system', 'similar tool']);
  const value = vhas(top, ['nao entendi', 'pra que serve', 'nao preciso', 'nao faz sentido', 'nao vejo valor', 'do not understand', 'don\'t understand', 'do not need', 'why do i need', 'no value']); // i18n-exempt: Portuguese keyword/input data
  let obj = 'nenhuma';
  if (price) obj = 'preco';
  else if (timing) obj = 'momento_ruim';
  else if (trust) obj = 'confianca_no_resultado';
  else if (partner) obj = 'precisa_consultar_socio';
  else if (competitor) obj = 'ja_usa_concorrente';
  else if (value) obj = 'nao_entendeu_valor';
  const buy = vhas(top, ['pode mandar o contrato', 'manda o contrato', 'quero comecar', 'quero fechar', 'fechado', 'aceito', 'vamos comecar', 'pode comecar', 'agendar', 'manda o link', 'como faco para comecar', 'quero o piloto', 'send the contract', 'let us start', 'let\'s start', 'i accept', 'iam in', 'i\'m in', 'sign me up', 'start the pilot', 'book it', 'go ahead']); // i18n-exempt: Portuguese keyword/input data
  const greeting = vhas(top, ['ola', 'oi', 'bom dia', 'boa tarde', 'boa noite', 'hello', 'hi ', 'good morning', 'good afternoon']);
  const hasQuestion = top.includes('?') || vhas(top, ['como', 'quanto', 'qual', 'quando', 'onde', 'por que', 'pode', 'how', 'what', 'when', 'where', 'why', 'can you']); // i18n-exempt: Portuguese keyword/input data
  const positive = vhas(top, ['gostei', 'interessante', 'legal', 'otimo', 'perfeito', 'faz sentido', 'quero', 'great', 'nice', 'interesting', 'sounds good', 'perfect', 'i want']);
  const angry = vhas(top, ['absurdo', 'ridiculo', 'pessimo', 'horrivel', 'nao aguento', 'ridiculous', 'terrible', 'awful', 'angry']); // i18n-exempt: Portuguese keyword/input data
  const sinal = buy ? 0.92 : (obj === 'preco' ? 0.18 : obj === 'momento_ruim' ? 0.1 : greeting ? 0.15 : positive ? 0.65 : hasQuestion ? 0.35 : 0.25);
  const sentLevel = angry ? 0 : obj === 'preco' ? 1 : obj !== 'nenhuma' ? 2 : buy ? 4 : positive ? 3 : 2;
  let stage = 'descoberta';
  if (buy) stage = 'fechamento';
  else if (obj !== 'nenhuma' || vhas(all, ['preco', 'plano', 'valor', 'contrato', 'piloto', 'garantia', 'desconto', 'price', 'plan', 'contract', 'pilot', 'guarantee'])) stage = 'negociacao'; // i18n-exempt: Portuguese keyword/input data
  else if (vhas(all, ['atendix', 'sistema', 'funciona', 'recurso', 'audio', 'agendamento', 'feature', 'automation', 'whatsapp'])) stage = 'apresentacao';
  else if (greeting && !hasQuestion) stage = 'abertura';
  const cards = Object.keys(CARDS);
  let card = 'pergunta_aberta';
  if (buy) card = 'fechamento_direto';
  else if (obj === 'preco') card = vhas(top, ['parcel', 'mensalidade', 'fluxo de caixa', 'cash flow', 'installment']) ? 'parcelamento' : 'roi_30_dias'; // i18n-exempt: Portuguese keyword/input data
  else if (obj === 'momento_ruim') card = 'urgencia_real';
  else if (obj === 'confianca_no_resultado') card = 'piloto_14_dias';
  else if (obj === 'precisa_consultar_socio') card = 'quem_mais_decide';
  else if (obj === 'ja_usa_concorrente') card = 'tabela_concorrente';
  else if (obj === 'nao_entendeu_valor') card = 'resumir_valor';
  else if (positive && hasQuestion) card = 'case_parecido';
  else if (greeting && !hasQuestion) card = 'validar_e_ouvir';
  const risk = buy ? 0.08 : obj === 'preco' && timing ? 0.82 : obj !== 'nenhuma' ? 0.62 : 0.3;
  const close = buy ? 0.9 : obj === 'preco' ? 0.22 : obj !== 'nenhuma' ? 0.35 : positive ? 0.58 : 0.4;
  if (parcial && !top.trim()) { /* keep neutral while the utterance is incomplete */ }
  return interpretar({
    objecao: { choice: obj, confidence: 0.86, probabilities: vdist(Object.keys(OBJECOES), obj) },
    sinal_compra: { type: 'noul', noul: sinal },
    sentimento: { type: 'score', score: sentLevel, probabilities: vdist(['0', '1', '2', '3', '4'], String(sentLevel)) },
    estagio: { choice: stage, probabilities: vdist(ORDEM_ESTAGIOS, stage) },
    proximo_passo: { choice: card, confidence: 0.86, probabilities: vdist(cards, card) },
    risco_perder: { type: 'noul', noul: risk },
    chance_fechar: { type: 'noul', noul: close },
  });
}
