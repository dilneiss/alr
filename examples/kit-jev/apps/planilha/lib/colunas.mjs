// Predictive Spreadsheet: how a column title becomes typed questions for Jev.
// Title rules: ending in "?" → yes/no (noul); "Prefix: a, b, c" → categories (choice + "other");
// any other title → Jev selects one of the MODELS below (a "meta" choice question).
// All displayed text is written here; Jev only selects, scores, and estimates.

export const MODELOS = {
  urgencia: {
    kind: 'score', rotulo: 'Urgency scale (0–4)', curto: 'urgency 0–4', paleta: 'risco',
    meta: 'Urgency: how quickly each row needs a response or action (titles such as "Urgency", "Urgent", "Response deadline", "Reply today")',
    pergunta: 'how urgent is this row — how quickly does it need a response or action?',
    niveis: ['None: only a comment, compliment, or conversation; no request', 'Low: a question or request that can wait a few days', 'Medium: worth replying within one day', 'High: needs a response today (hot lead, blocking issue)', 'Critical: ongoing loss, threat (consumer protection agency, lawsuit, cancellation), or immediate deadline'],
    curtos: ['none', 'low', 'medium', 'high', 'critical'],
  },
  sentimento: {
    kind: 'choice', rotulo: 'Sentiment (positive · neutral · negative · mixed)', curto: 'sentiment',
    meta: 'Overall sentiment or emotion in the row (titles such as "Sentiment", "Mood", "Satisfaction", "Positive or negative", "Emotion")',
    pergunta: 'what is the overall sentiment of this row?',
    opcoes: { positive: 'Positive: satisfied, praises, thanks, or shows enthusiasm', neutral: 'Neutral: informative, a question, or a request with no clear emotion', negative: 'Negative: dissatisfied, complains, criticizes, angry, or disappointed (including irony)', mixed: 'Mixed: positive and negative points at the same time' },
    cores: { positive: 'verde', neutral: 'cinza', negative: 'vermelho', mixed: 'ambar' }, // i18n-exempt: internal palette tokens
  },
  intencao_compra: {
    kind: 'score', rotulo: 'Purchase intent (0–3)', curto: 'intent 0–3', paleta: 'quente',
    meta: 'Strength of purchase intent on a scale (titles such as "Purchase intent", "Chance to close", "Lead temperature", "Hot lead", "Will buy")',
    pergunta: 'what is the purchase intent level of the person who wrote this row?',
    niveis: ['None: no interest in buying', 'Curious: vague interest in the topic, without mentioning a purchase', 'Interested: asks about price, terms, content, or warranty', 'Ready to buy: asks for a link or payment method, or says they will buy'],
    curtos: ['none', 'curious', 'interested', 'ready'],
  },
  prioridade: {
    kind: 'score', rotulo: 'Support priority (low → highest)', curto: 'priority', paleta: 'quente',
    meta: 'Priority for handling this row first, combining business value and urgency (titles such as "Priority", "Handle first", "Importance", "Queue")',
    pergunta: 'what priority should the team assign to this row, considering business value and urgency?',
    niveis: ['Low: can wait or be ignored', 'Normal: handle in the regular queue', 'High: handle today; meaningful value or risk', 'Highest: handle now; high value or serious risk'],
    curtos: ['low', 'normal', 'high', 'highest'],
  },
  risco_churn: {
    kind: 'score', rotulo: 'Cancellation / customer loss risk (0–4)', curto: 'risk 0–4', paleta: 'risco',
    meta: 'Risk that the person will cancel, give up, request a refund, or never buy again (titles such as "Cancellation risk", "Churn", "At-risk customer", "Will buy again")',
    pergunta: 'what is the risk of losing this person as a customer (cancellation, refund request, or never buying again)?',
    niveis: ['None: satisfied and likely to remain a customer', 'Low: slight dissatisfaction', 'Medium: dissatisfied and may leave', 'High: very dissatisfied; mentions canceling, returning, or not buying again', 'Critical: demands a refund, threatens legal action, or has decided to leave'],
    curtos: ['none', 'low', 'medium', 'high', 'critical'],
  },
  senioridade: {
    kind: 'score', rotulo: 'Seniority (intern → expert)', curto: 'seniority', paleta: 'neutro', // i18n-exempt: stable palette token.
    meta: 'Professional seniority level (titles such as "Seniority", "Level", "Junior, mid-level, or senior", "Experience level")',
    pergunta: 'what is this person’s professional seniority in their field?',
    niveis: ['Intern / beginner: studying or no professional experience', 'Junior: up to about 2 years, needs supervision', 'Mid-level: 3 to 5 years, works independently', 'Senior: 6+ years, technical leader who mentors others', 'Expert / leadership: designs systems, leads teams, or is an industry authority'],
    curtos: ['intern', 'junior', 'mid-level', 'senior', 'expert'],
  },
  fit_vaga: {
    kind: 'score', rotulo: 'Role fit (0–4)', curto: 'fit 0–4', paleta: 'bom',
    meta: 'Candidate fit for the role described in context (titles such as "Role fit", "Match", "Candidate fit", "Hire", "Fits the role")',
    pergunta: 'how well does this person fit the role described in the context (stack, seniority, and experience)?',
    niveis: ['None: field or stack is unrelated to the role', 'Weak: key requirements are missing', 'Partial: meets some stack or seniority requirements', 'Good: meets nearly all requirements', 'Excellent: ideal stack, seniority, and experience for the role'],
    curtos: ['none', 'weak', 'partial', 'good', 'excellent'],
  },
  tom: {
    kind: 'score', rotulo: 'Tone / formality (informal → formal)', curto: 'formality', paleta: 'neutro', // i18n-exempt: stable palette token.
    meta: 'Tone or level of writing formality (titles such as "Tone", "Formality", "Language", "Is formal")',
    pergunta: 'how formal is the writing in this row?',
    niveis: ['Very informal: slang, abbreviations, emojis, no punctuation', 'Informal: casual conversation', 'Neutral', 'Formal: careful and polite language', 'Very formal: corporate or official language'],
    curtos: ['very informal', 'informal', 'neutral', 'formal', 'very formal'],
  },
  toxicidade: {
    kind: 'score', rotulo: 'Toxicity (0–3)', curto: 'toxicity 0–3', paleta: 'risco',
    meta: 'Level of aggression, insult, or toxicity (titles such as "Toxicity", "Aggression", "Rudeness", "Offensive")',
    pergunta: 'how toxic or aggressive is the text in this row?',
    niveis: ['Respectful: polite or neutral', 'Harsh: irritated, impatient, or sarcastic, without insults', 'Offensive: insults, mockery, or disrespect', 'Abusive: threats, personal attacks, or hate speech'],
    curtos: ['respectful', 'harsh', 'offensive', 'abusive'],
  },
  qualidade_escrita: {
    kind: 'score', rotulo: 'Writing quality (0–4)', curto: 'writing 0–4', paleta: 'bom',
    meta: 'Writing quality, clarity, and correctness (titles such as "Writing quality", "English", "Clarity", "Well written", "Spelling errors")',
    pergunta: 'how good is the writing in this row (clarity, grammar, and spelling)?',
    niveis: ['Very poor: confusing, with many errors', 'Weak: several errors or unclear', 'Fair: understandable, with some errors', 'Good: clear and nearly error-free', 'Excellent: clear, well-structured, and error-free'],
    curtos: ['very poor', 'weak', 'fair', 'good', 'excellent'],
  },
  idioma: {
    kind: 'choice', rotulo: 'Language', curto: 'language',
    meta: 'Language used in the row (titles such as "Language", "Which language", "Written in")',
    pergunta: 'what language is the text in this row written in?',
    opcoes: { Portuguese: 'Portuguese', English: 'English', Spanish: 'Spanish', Other: 'Another language, or only emojis/numbers' },
    cores: { Portuguese: 'verde', English: 'azul', Spanish: 'ambar', Other: 'cinza' }, // i18n-exempt: internal palette tokens
  },
  spam: {
    kind: 'noul', rotulo: 'Is it spam or a scam? (yes/no)', curto: 'spam?', alerta: true,
    meta: 'Detect spam, scams, bots, or unsolicited advertising (titles such as "Spam", "Scam", "Bot", "Fake", "Junk")',
    pergunta: 'is this row spam, a scam, a bot, or unsolicited advertising?',
  },
  reembolso: {
    kind: 'noul', rotulo: 'Requests a refund or exchange? (yes/no)', curto: 'refund?', alerta: true,
    meta: 'Detect refund, chargeback, return, exchange, or cancellation requests (titles such as "Refund request", "Return", "Chargeback", "Exchange", "Cancellation")',
    pergunta: 'does the person who wrote this row request a refund, chargeback, return, exchange, or cancellation?',
  },
  concorrente: {
    kind: 'noul', rotulo: 'Mentions a competitor? (yes/no)', curto: 'competitor?', alerta: true,
    meta: 'Detect mentions of competitors, other stores, brands, or alternative platforms (titles such as "Mentions competitor", "Competition", "Mentions another store")',
    pergunta: 'does this row mention a competitor, another store, brand, or alternative platform?',
  },
  sarcasmo: {
    kind: 'noul', rotulo: 'Is it ironic or sarcastic? (yes/no)', curto: 'irony?', alerta: true,
    meta: 'Detect irony or sarcasm (titles such as "Sarcasm", "Irony", "Is ironic", "Mockery")',
    pergunta: 'is the text in this row ironic or sarcastic (saying the opposite of what it means)?',
  },
  intencao: {
    kind: 'choice', rotulo: 'Message intent', curto: 'intent',
    meta: 'Classify the intent or reason for contact (titles such as "Intent", "Reason for contact", "Lead type", "What the person wants")',
    pergunta: 'what is the main intent of the person who wrote this row?',
    opcoes: { buy: 'Wants to buy or hire', 'ask price': 'Asks about price, terms, or details before deciding', partnership: 'Proposes a partnership, advertising, collaboration, event, or interview', support: 'Needs help with access, a technical question, or a complaint', compliment: 'Praises, thanks, or simply interacts', spam: 'Spam, scam, or advertising', other: 'Another intent' },
    cores: { buy: 'verde', 'ask price': 'lima', partnership: 'violeta', support: 'ambar', compliment: 'rosa', spam: 'vermelho', other: 'cinza' }, // i18n-exempt: internal palette tokens
  },
  assunto: {
    kind: 'choice', rotulo: 'Main topic', curto: 'topic',
    meta: 'Main subject, theme, or category in the row when no options were provided (titles such as "Subject", "Topic", "Category", "About")',
    pergunta: 'what is the main topic of this row?',
    opcoes: { product: 'Product quality, operation, features, or defect', price: 'Price, value, discount, or payment', delivery: 'Delivery, shipping, deadline, or dispatch', support: 'Customer service, support, or exchange', 'technical question': 'Technical or content question', business: 'Business proposal, partnership, or job opening', other: 'Another topic' },
    cores: { product: 'violeta', price: 'lima', delivery: 'azul', support: 'ambar', 'technical question': 'ciano', business: 'rosa', other: 'cinza' }, // i18n-exempt: internal palette tokens
  },
  problema: {
    kind: 'choice', rotulo: 'Reported problem', curto: 'problem',
    meta: 'Problem, defect, or reason for a complaint reported in the row (titles such as "Problem", "Defect", "Complaint reason", "What went wrong")',
    pergunta: 'what is the main problem reported in this row?',
    opcoes: { none: 'No problem: compliment or neutral comment', delay: 'Delay, lost package, or delivery failure', defect: 'Defective, broken, or non-working product', size: 'Wrong size or measurement', 'different from listing': 'Item differs from its listing (color, model, missing parts)', support: 'Poor customer service or no response', billing: 'High price or incorrect charge', other: 'Another problem' },
    cores: { none: 'verde', delay: 'azul', defect: 'vermelho', size: 'violeta', 'different from listing': 'rosa', support: 'ambar', billing: 'laranja', other: 'cinza' }, // i18n-exempt: internal palette tokens
  },
  proxima_acao: {
    kind: 'choice', rotulo: 'Recommended next action', curto: 'next action',
    meta: 'Recommend the next action or routing for the row (titles such as "Next action", "What to do", "Route to", "How to reply", "Action")',
    pergunta: 'what should the team do next for this row?',
    opcoes: { 'send purchase link': 'Send the payment link and close the sale', 'send pricing': 'Send price, terms, and details', 'send to support': 'Route to support to resolve an issue', 'send to partnerships': 'Route to the business or partnerships team', thank: 'Thank them and maintain the relationship', 'ignore / block': 'Ignore, block, or report spam or a scam', 'ask for details': 'Ask for more information before acting' },
    cores: { 'send purchase link': 'verde', 'send pricing': 'lima', 'send to support': 'ambar', 'send to partnerships': 'violeta', thank: 'rosa', 'ignore / block': 'vermelho', 'ask for details': 'azul' }, // i18n-exempt: internal palette tokens
  },
  nota_prevista: {
    kind: 'score', rotulo: 'Predicted rating (1–5 stars)', curto: 'stars 1–5', paleta: 'bom', base: 1,
    meta: 'Predict the star rating or numeric satisfaction from the text (titles such as "Predicted rating", "Stars", "Text rating", "Satisfaction from 1 to 5", "NPS")',
    pergunta: 'based on the text in this row, what rating from 1 to 5 stars would the person give?',
    niveis: ['1 star: very dissatisfied', '2 stars: dissatisfied', '3 stars: neutral or divided', '4 stars: satisfied', '5 stars: delighted'],
    curtos: ['1 ★', '2 ★', '3 ★', '4 ★', '5 ★'],
  },
  potencial: {
    kind: 'score', rotulo: 'Business potential (0–4)', curto: 'potential 0–4', paleta: 'quente',
    meta: 'Revenue, reach, or influence potential the row represents for the business (titles such as "Potential", "Lead value", "Influence", "Opportunity size", "Worth pursuing")',
    pergunta: 'what business potential does this row represent (revenue, reach, or influence)?',
    niveis: ['None: no business value', 'Low', 'Medium', 'High', 'Very high: major revenue or reach opportunity'],
    curtos: ['none', 'low', 'medium', 'high', 'very high'],
  },
  escala: {
    kind: 'score', generico: true, rotulo: 'Generic scale (0–4): how much does it show “{t}”?', curto: 'scale 0–4', paleta: 'neutro', // i18n-exempt: stable palette token.
    meta: 'Generic 0–4 scale for a quality, degree, or intensity not covered by a specific model above (titles such as "Creativity", "Enthusiasm", "Level of detail", "Professionalism", "Patience")',
    pergunta: 'on a scale from 0 to 4, how much does this row show "{t}"?',
    niveis: ['0 — not at all: the row does not show it', '1 — a little', '2 — moderately', '3 — a lot', '4 — very strongly or completely'],
    curtos: ['not at all', 'a little', 'medium', 'a lot', 'fully'],
  },
  simnao: {
    kind: 'noul', generico: true, rotulo: 'Generic yes/no: “{t}”', curto: 'yes/no',
    meta: 'Generic yes/no: whether the row has a feature not covered by a model above (titles such as "Has children", "Lives in the Northeast", "Mentions AI", "Mentions a deadline", "Company")',
    pergunta: 'for this row, is "{t}" true?',
  },
};

export const MODELO_IDS = Object.keys(MODELOS);

// i18n-exempt: recognize Portuguese category markers as user input.
const OUTRO_RE = /^(other|others|another|none|n\/a|outro|outros|outra|outras|nenhum|nenhuma)$/i;
export const LIMITES = { titulo: 80, opcoes: 12, opcao: 40 };

export function limparTitulo(t) {
  return String(t == null ? '' : t).replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, LIMITES.titulo);
}

// Deterministic title rules (do not require Jev).
export function regraDoTitulo(titulo) {
  const t = limparTitulo(titulo);
  if (!t) return { erro: 'Enter a title for the column.' };
  if (t.endsWith('?')) {
    if (t.replace(/[?\s¿]/g, '').length < 2) return { erro: 'Enter a question, for example "Buy?".' };
    return { regra: 'pergunta', titulo: t }; // i18n-exempt: stable rule and schema values.
  }
  const i = t.indexOf(':');
  if (i > 0) {
    const prefixo = t.slice(0, i).trim();
    const partes = t.slice(i + 1).split(/[,;|/]/).map((s) => s.trim().replace(/\.$/, '')).filter(Boolean);
    if (prefixo && partes.length >= 2) {
      const vistos = new Set(); const opcoes = [];
      for (const p of partes) {
        const op = p.slice(0, LIMITES.opcao);
        const k = op.toLocaleLowerCase('pt-BR');
        if (vistos.has(k) || OUTRO_RE.test(op)) continue;
        vistos.add(k); opcoes.push(op);
        if (opcoes.length >= LIMITES.opcoes) break;
      }
      if (opcoes.length >= 2) return { regra: 'categorias', titulo: t, prefixo, opcoes };
    }
  }
  return { regra: 'modelo', titulo: t };
}

const PALETA_CHOICE = ['violeta', 'ciano', 'ambar', 'rosa', 'verde', 'azul', 'laranja', 'lima', 'vermelho', 'teal', 'indigo', 'fucsia'];

// Column specification (sent to the client for rendering and returned to the server only as {title, model}).
export function specDaColuna(titulo, modeloForcado) {
  const r = regraDoTitulo(titulo);
  if (r.erro) return r;
  const t = r.titulo;
  if (!modeloForcado && r.regra === 'pergunta') { // i18n-exempt: stable rule value.
    return { kind: 'noul', titulo: t, fonte: 'pergunta', modelo: null, rotulo: 'Yes/no column', curto: 'yes/no', pergunta: t, explicacao: 'the title ends with "?" → each row receives a probability of "yes"' }; // i18n-exempt: stable schema field names and source value.
  }
  if (!modeloForcado && r.regra === 'categorias') {
    const opcoes = [...r.opcoes, 'other'];
    const cores = {}; opcoes.forEach((o, i) => { cores[o] = o === 'other' ? 'cinza' : PALETA_CHOICE[i % PALETA_CHOICE.length]; });
    return { kind: 'choice', titulo: t, fonte: 'categorias', modelo: null, rotulo: `Categories: ${r.opcoes.join(', ')} + other`, curto: `${opcoes.length} categories`, prefixo: r.prefixo, opcoes, cores, explicacao: `"${r.prefixo}:" followed by options → Jev chooses one category per row` };
  }
  if (!modeloForcado) return { pendente: true, titulo: t };
  const m = MODELOS[modeloForcado];
  if (!m) return { erro: 'Unknown column type.' };
  const nome = r.regra === 'categorias' ? r.prefixo : t.replace(/\?+$/, '');
  const sub = (s) => s.replaceAll('{t}', nome);
  const base = { titulo: t, fonte: 'modelo', modelo: modeloForcado, kind: m.kind, rotulo: sub(m.rotulo), curto: m.curto, pergunta: sub(m.pergunta), alerta: !!m.alerta };
  if (m.kind === 'score') Object.assign(base, { niveis: m.niveis.map(sub), curtos: m.curtos, paleta: m.paleta, base: m.base || 0 });
  if (m.kind === 'choice') {
    const opcoes = Object.keys(m.opcoes);
    const cores = {}; opcoes.forEach((o, i) => { cores[o] = (m.cores && m.cores[o]) || PALETA_CHOICE[i % PALETA_CHOICE.length]; });
    Object.assign(base, { opcoes, descricoes: m.opcoes, cores });
  }
  return base;
}

// Jev question for ONE row (id), based on the specification.
// compact=true (large spreadsheets): long criteria go into state once (see extrasDoEstado), and each
// question carries only short labels — about 25% fewer tokens, measured with 88–95% agreement on score levels.
export function perguntaDaLinha(spec, id, compacto = false) {
  if (spec.fonte === 'pergunta') { // i18n-exempt: stable source value.
    return { type: 'noul', instructions: `Row ${id}: ${spec.pergunta}` }; // i18n-exempt: stable schema field name.
  }
  if (spec.fonte === 'categorias') {
    const criteria = {};
    for (const o of spec.opcoes) criteria[o] = o === 'other' ? 'None of the other options applies to this row' : `${spec.prefixo}: ${o}`;
    return { type: 'choice', instructions: `Row ${id}: which "${spec.prefixo}" option best describes this row?`, criteria };
  }
  const m = MODELOS[spec.modelo];
  const q = { type: m.kind, instructions: `Row ${id}: ${spec.pergunta}` }; // i18n-exempt: stable schema field name.
  if (m.kind === 'score') q.criteria = compacto ? spec.curtos.map((c, i) => `${i} — ${c}`) : spec.niveis;
  if (m.kind === 'choice') { q.criteria = {}; for (const [k, d] of Object.entries(m.opcoes)) q.criteria[k] = compacto ? k : d; }
  return q;
}

export function extrasDoEstado(spec, compacto) {
  if (!compacto || spec.fonte !== 'modelo') return {};
  const m = MODELOS[spec.modelo];
  if (m.kind === 'score') return { escala_da_coluna: spec.niveis.map((d, i) => `${i} — ${d}`) };
  if (m.kind === 'choice') return { opcoes_da_coluna: m.opcoes };
  return {};
}

// "Meta" question: what kind of column does the person want, based only on the title?
export function perguntaMeta(titulo, planilha) {
  const criteria = {};
  for (const [id, m] of Object.entries(MODELOS)) criteria[id] = m.meta;
  const state = {
    titulo_da_nova_coluna: titulo,
    planilha: planilha.nome,
    contexto: planilha.descricao,
    colunas_existentes: planilha.colunas,
    exemplo_de_linha: planilha.exemplo,
  };
  const questions = {
    modelo: {
      type: 'choice',
      instructions: `In a spreadsheet, someone created a new column by typing only the title "${titulo}" and wants every row filled automatically. Which column model best matches what they want? Prefer a specific model when the title fits; use the generic "escala" or "simnao" models only when no specific model applies.`,
      criteria,
    },
  };
  return { state, questions };
}
