// Mini Cluely policy — who decides what.
//   Jev (TypeSafe): WHEN to help, WHICH help, WHO spoke, which TONE, which CONVERSATION MODE, what matters on the SCREEN
//                   and where to take the context from for a free question. It only chooses and estimates (probabilities).
//   Fast text model (Qwen3-4B on the server): writes the help text, with a short prompt assembled from
//                   Jev decisions. Prompt organized to reuse the llama.cpp cache (stable prefix).
// Every label the interface shows is written here; no keyword decides anything in the code.

export const LIMITES = {
  fala: 600, falaMin: 2, historico: 40, contexto: 1500, papel: 80, pergunta: 400,
  imagemBytes: 3_200_000, linhasJev: 44, ocrChars: 3200,
  escutaPorSessao: 1500, escritasPorSessao: 120, telasPorSessao: 80, transcricoesPorSessao: 600,
};

// thresholds calibrated in test/avaliar.mjs (3 scripts, 40 utterances)
export const LIMIAR = { mostrar: 0.6, pergunta: 0.45, termo: 0.7, sugerir: 0.4, nota: 0.7, momento: 0.45, linha: 0.5, telaSugerir: 0.55, fato: 0.45, rascunho: 0.55, geral: 0.6 };

// ---------------------------------------------------------------- listening (1 call per utterance)
export const MOMENTOS = {
  pergunta_para_voce: { label: 'Question for you', icone: '❓', cor: '#22d3ee',
    criterio: 'The utterance asks a question that You need to answer now (how it works, price, deadline, number, opinion, whether something can be done, who will do it)' },
  objecao: { label: 'Objection or complaint', icone: '🛡️', cor: '#f87171',
    criterio: 'The utterance shows resistance, a complaint, fear or concern (found it expensive, no time, does not trust, afraid of data leaks, unhappy, needs to think or ask someone)' },
  termo_tecnico: { label: 'Technical term', icone: '📖', cor: '#a78bfa',
    criterio: 'The utterance uses an acronym, jargon or technical term that may need an explanation (e.g. CAC, LTV, churn, API, SLA, ROI)' },
  tarefa_ou_prazo: { label: 'Task or deadline', icone: '✅', cor: '#34d399',
    criterio: 'Someone asks for, promises or takes on a task, delivery or deadline (send the proposal, send the ticket number, by Friday, I will handle it)' },
  decisao: { label: 'Decision', icone: '🏁', cor: '#fbbf24',
    criterio: 'An agreement or a decision is closed (so that is settled, let us do it, approved, go ahead)' },
  dado_importante: { label: 'Important fact', icone: '📌', cor: '#60a5fa',
    criterio: 'The utterance states a number, requirement, constraint, goal or fact of the situation that is worth noting' },
  explicacao_de_voce: { label: 'You leading', icone: '🗣️', cor: '#9ca3af',
    criterio: 'It is You explaining, presenting, answering or asking something to move the conversation along' },
  conversa_social: { label: 'Small talk', icone: '👋', cor: '#6b7280',
    criterio: 'Greeting, thanks, goodbye or idle chat, with no work content' },
};

export const AJUDAS = {
  responder: { label: 'Suggested answer', icone: '💬', criterio: 'Suggest what You can answer to the question just asked' },
  contornar: { label: 'How to handle it', icone: '🛡️', criterio: 'Suggest how You can acknowledge and handle the objection, complaint or concern that just came up' },
  explicar_termo: { label: 'Term explained', icone: '📖', criterio: 'Explain to You the acronym or technical term that just came up' },
  anotar: { label: 'Just note it', icone: '📝', criterio: 'No suggestion needed now: it is only worth recording in the notes (task, deadline, decision or fact)' },
  nenhuma: { label: 'Nothing now', icone: '🤫', criterio: 'No help: normal conversation, You are leading it well, or it is small talk' },
};
export const AJUDAS_LLM = new Set(['responder', 'contornar', 'explicar_termo']);

export const TONS = {
  consultivo: { label: 'consultative', criterio: 'Consultative: understands the situation and guides, with questions' },
  confiante: { label: 'confident', criterio: 'Confident: sure and direct, conveys certainty' },
  empatico: { label: 'empathetic', criterio: 'Empathetic: acknowledges the feeling before solving (irritation, fear, frustration)' },
  tecnico: { label: 'technical', criterio: 'Technical: precise, with terms and numbers' },
  objetivo: { label: 'direct', criterio: 'Direct: short and practical, no beating around the bush' },
};

export const MODOS = {
  vendas: { label: 'Sales', icone: '💼', criterio: 'Sale or commercial negotiation with a client' },
  reuniao_de_equipe: { label: 'Team meeting', icone: '🗂️', criterio: 'Work meeting among colleagues: goals, decisions, tasks' },
  atendimento: { label: 'Support', icone: '🎧', criterio: 'Customer service or support for a client with a problem, request or complaint' },
  entrevista: { label: 'Interview', icone: '🧑‍💼', criterio: 'Job or hiring interview' },
  aula_ou_palestra: { label: 'Class', icone: '🎓', criterio: 'Class, talk or training' },
  conversa_informal: { label: 'Casual chat', icone: '☕', criterio: 'Personal or informal conversation, with no work agenda' },
};

export const SENTIMENTO = ['Very negative', 'Negative', 'Neutral', 'Positive', 'Very positive'];
const SENTIMENTO_CRIT = [
  'Very negative: irritated, hostile or set on giving up',
  'Negative: distrustful, bothered, worried or resistant',
  'Neutral: objective, no clear emotion',
  'Positive: interested, receptive, cooperating',
  'Very positive: excited, convinced, grateful',
];

// What a good conversation of each type covers (live checklist; feeds the "follow-up questions")
export const COBERTURA = {
  vendas: { dor: 'the pain or the client’s problem', impacto: 'the size of the problem (numbers, losses, time)', decisor: 'who decides or approves the purchase',
    orcamento: 'budget or price', prazo: 'when the client needs it solved', proximo_passo: 'the agreed next step (proposal, meeting, trial)' },
  reuniao_de_equipe: { objetivo: 'the goal of the meeting', decisao: 'the main decision', responsaveis: 'who is responsible for each task',
    prazos: 'the delivery deadlines', riscos: 'risks or blockers', proximo_passo: 'the next step or the next meeting' },
  atendimento: { problema: 'the client’s problem', pedido: 'the order number or the client identification', solucao: 'the solution offered',
    prazo: 'the deadline of the solution', retorno: 'how the client will get the follow-up (email, ticket)', satisfacao: 'whether the client was satisfied' },
  generico: { objetivo: 'the goal of the conversation', problema: 'the main problem', decisao: 'any decision', responsaveis: 'who does what',
    prazos: 'deadlines', proximo_passo: 'the next step' },
};
export const ROTULOS_COBERTURA = {
  dor: 'Pain', impacto: 'Impact', decisor: 'Decision maker', orcamento: 'Budget', prazo: 'Deadline', proximo_passo: 'Next step',
  objetivo: 'Goal', decisao: 'Decision', responsaveis: 'Owners', prazos: 'Deadlines', riscos: 'Risks',
  problema: 'Problem', pedido: 'Request', solucao: 'Solution', retorno: 'Follow-up', satisfacao: 'Satisfaction',
};
export const cobDoModo = (modo) => COBERTURA[modo] ? modo : 'generico';

const mapa = (o) => Object.fromEntries(Object.entries(o).map(([k, v]) => [k, v.criterio]));
const limpa = (s, max) => String(s == null ? '' : s).replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, ' ').replace(/[ \t]+/g, ' ').trim().slice(0, max);
export const rotulo = (q) => (q === 'v' ? 'You' : q === 'o' ? 'The other person' : 'Someone');

// User context (preset or free text), always sanitized on the server
export function normalizarContexto(c, presets) {
  const base = (presets || []).find((p) => p.id === (c && c.id)) || (presets || []).find((p) => p.id === 'livre') || {};
  const texto = limpa(c && typeof c.texto === 'string' ? c.texto.replace(/\r/g, '') : base.texto, LIMITES.contexto).replace(/ ?\n ?/g, '\n');
  const papel_voce = limpa((c && c.papel_voce) || base.papel_voce || 'the copilot user', LIMITES.papel);
  const papel_outro = limpa((c && c.papel_outro) || base.papel_outro || 'the other person in the conversation', LIMITES.papel);
  const termosTxt = limpa(c && typeof c.termos === 'string' ? c.termos.replace(/\r/g, '') : base.termos, 600).replace(/ ?\n ?/g, '\n');
  const termos = termosTxt.split(/[\n,;]+/).map((t) => t.trim()).filter((t) => t.length >= 2 && t.length <= 40).slice(0, 40);
  return { id: base.id || 'livre', texto, papel_voce, papel_outro, termos, modo: MODOS[c && c.modo] ? c.modo : (base.modo || null) };
}

// Context facts (one line = one fact; long lines become sentences): Jev CHOOSES the one that answers the utterance — it is a
// "search by choice", instant and without a text model, that shows up on screen before the text AI finishes writing.
export function fatosDoContexto(ctx) {
  const fatos = [];
  for (const linha of String(ctx.texto || '').split('\n')) {
    const l = linha.trim();
    if (l.length < 8) continue;
    const partes = l.length <= 220 ? [l] : l.split(/(?<=[.!?])\s+/).reduce((acc, f) => {
      if (acc.length && (acc[acc.length - 1] + ' ' + f).length <= 220) acc[acc.length - 1] += ' ' + f; else acc.push(f);
      return acc;
    }, []);
    for (const f of partes) if (f.trim().length >= 8 && fatos.length < 14) fatos.push({ id: 'f' + (fatos.length + 1), t: f.trim().slice(0, 240) });
  }
  return fatos;
}

export function normalizarHistorico(h) {
  if (!Array.isArray(h)) return [];
  return h.slice(-LIMITES.historico).map((x) => ({ q: ['v', 'o'].includes(x && x.q) ? x.q : '?', t: limpa(x && x.t, LIMITES.fala) })).filter((x) => x.t.length >= LIMITES.falaMin);
}

export function perguntasEscuta(ctx, { modoCob = 'generico', pendente = false, fatos = [], ajustes = {}, rascunho = false } = {}) {
  const q = {
    quem_fala: { type: 'choice', instructions: 'Who said the CURRENT UTTERANCE? There is no voice identification: decide from the content, from each person’s role and from the conversation so far.',
      criteria: { voce: `You, ${ctx.papel_voce}: speak as ${ctx.papel_voce} (explain, offer, confirm, lead from Your side)`,
        outra_pessoa: `The other person, ${ctx.papel_outro}: speak as ${ctx.papel_outro} (tell their situation, ask, question, request, complain or decide)` } },
    momento: { type: 'choice', instructions: 'What happens in the CURRENT UTTERANCE?', criteria: mapa(MOMENTOS) },
    precisa_ajuda: { type: 'noul', instructions: 'Would showing a suggestion NOW on the copilot screen help You, without getting in the way?',
      criteria: { true: 'Yes: the other person asked a question, raised an objection or a complaint that You need to answer, or a technical term came up that is worth explaining',
        false: 'No: normal conversation, it is You speaking, or a suggestion now would only get in the way' } },
    ajuda: { type: 'choice', instructions: 'Which help should the copilot show You now?', criteria: mapa(AJUDAS) },
    urgencia: { type: 'score', instructions: 'How urgently do You need to react to the current utterance?',
      criteria: ['None: there is nothing to answer', 'Low: can be handled later', 'Medium: should be handled in this conversation', 'High: must be answered now, the person is waiting'] },
    tom: { type: 'choice', instructions: 'Which tone should You use when answering now?', criteria: mapa(TONS) },
    modo: { type: 'choice', instructions: 'What kind of conversation is this?', criteria: mapa(MODOS) },
    sentimento: { type: 'score', instructions: 'How is the OTHER PERSON feeling, considering the conversation up to the current utterance?', criteria: SENTIMENTO_CRIT },
    tem_termo: { type: 'noul', instructions: `Does the CURRENT UTTERANCE have an acronym, jargon or technical term worth explaining in 1 line for You (${ctx.papel_voce}) or for whoever is watching?`,
      criteria: { true: 'Yes, it has a technical term or acronym worth explaining', false: 'No, only common words' } },
    importante: { type: 'noul', instructions: 'Does the CURRENT UTTERANCE bring something that should go into the meeting notes (task, deadline, decision, number, requirement or important question)?',
      criteria: { true: 'Yes, worth noting', false: 'No, it does not need to go into the notes' } },
    dono_tarefa: { type: 'choice', instructions: 'If the CURRENT UTTERANCE creates a task or commitment, whose is it?',
      criteria: { voce: 'You will do it', outra_pessoa: 'The other person will do it', ambos: 'Both will do it', nenhum: 'There is no task or commitment in this utterance' } },
  };
  q.conhecimento_geral = { type: 'noul', instructions: 'To help with the CURRENT UTTERANCE, is general outside knowledge needed (history, science, art, literature, geography, world facts) that is NOT in Your context nor in the conversation?',
    criteria: { true: 'Yes: it is a question or a general-knowledge subject, answered with an encyclopedia', false: 'No: it is about the product, the company, Your rules, the conversation itself, or small talk' } };
  if (pendente) q.respondeu = { type: 'noul', instructions: 'Does the CURRENT UTTERANCE answer the PENDING QUESTION?', criteria: { true: 'Yes, it answers (even if in part)', false: 'It does not answer' } };
  if (fatos.length) q.fato = { type: 'choice', instructions: 'Which fact from Your context answers, or helps You answer, what was said in the CURRENT UTTERANCE?',
    criteria: { ...Object.fromEntries(fatos.map((f) => [f.id, f.t])), nenhum: 'None of these facts helps with the current utterance' } };
  if (rascunho) q.rascunho_serve = { type: 'noul', instructions: 'An answer has already been prepared from inicio_da_fala. Does it still hold for the complete CURRENT UTTERANCE?',
    criteria: { true: 'Yes, the full utterance calls for the same answer', false: 'No, the rest of the utterance changed what needs to be answered' } };
  Object.assign(q, ajustes);
  for (const [k, desc] of Object.entries(COBERTURA[modoCob] || COBERTURA.generico)) {
    q['cob_' + k] = { type: 'noul', instructions: `In the conversation so far (including the current utterance), has ${desc} been mentioned yet?`, criteria: { true: 'Yes, it has been mentioned', false: 'It has not been mentioned yet' } };
  }
  return q;
}

export function estadoEscuta(ctx, { historico, fala, parcial, pendente, inicioDaFala }) {
  const s = {
    cena: 'An AI copilot follows a live conversation and helps "You", the user. The transcript comes from a microphone and does not say who spoke.',
    voce_e: ctx.papel_voce,
    outra_pessoa_e: ctx.papel_outro,
    sobre_voce: ctx.texto ? ctx.texto.slice(0, 520) : 'not informed',
    conversa_ate_agora: historico.length ? historico.slice(-6).map((h) => `${rotulo(h.q)}: ${h.t}`) : 'no utterances yet',
    fala_atual: fala,
    transcricao: 'Automatic, in English: technical terms may come out misspelled. Snippets like word⟨term?⟩ are suspected recognition errors.',
  };
  if (ctx.termos && ctx.termos.length) s.termos_que_voce_usa = ctx.termos.join(', ');
  if (inicioDaFala) s.inicio_da_fala = inicioDaFala;
  if (pendente) s.pergunta_pendente = pendente;
  if (parcial) s.observacao = 'The current utterance is still in progress (partial transcript).';
  return s;
}

const melhor = (a) => {
  const e = Object.entries((a && a.probabilities) || {}).sort((x, y) => y[1] - x[1]);
  return { k: (a && a.choice) || (e[0] && e[0][0]), p: e[0] ? e[0][1] : 0, seg: e[1] ? { k: e[1][0], p: e[1][1] } : null };
};
const noul = (a) => (a && typeof a.noul === 'number' ? a.noul : null);

// Decides what the interface does with the utterance. canal: 'misto' (Jev finds out who spoke) | 'o' | 'v'
export function interpretarEscuta(answers, { canal = 'misto', modoCob = 'generico', parcial = false, fatos = [] } = {}) {
  const a = answers || {};
  const quem = melhor(a.quem_fala), mom = melhor(a.momento), aj = melhor(a.ajuda), tom = melhor(a.tom), modo = melhor(a.modo), dono = melhor(a.dono_tarefa);
  const q = canal === 'o' || canal === 'v' ? canal : (quem.k === 'voce' ? 'v' : 'o');
  const precisa = noul(a.precisa_ajuda) ?? 0;
  const importante = noul(a.importante) ?? 0;
  const cob = {};
  for (const k of Object.keys(COBERTURA[modoCob] || COBERTURA.generico)) { const v = noul(a['cob_' + k]); if (v != null) cob[k] = v; }
  const termo = noul(a.tem_termo) ?? 0;
  // help written by the text model: Jev asks (tipo) and the thresholds confirm. A question/objection from You does not generate help.
  let tipo = AJUDAS_LLM.has(aj.k) ? aj.k : null;
  const pergunta = mom.k === 'pergunta_para_voce' && mom.p >= 0.5;
  if ((!tipo || (tipo === 'responder' && !pergunta)) && termo >= LIMIAR.termo && ['termo_tecnico', 'dado_importante', 'pergunta_para_voce'].includes(mom.k)) tipo = 'explicar_termo';
  if (tipo && tipo !== 'explicar_termo' && q === 'v') tipo = null;
  let acao = 'nada';
  if (tipo) {
    if (precisa >= LIMIAR.mostrar) acao = 'escrever';
    else if (tipo === 'responder' && pergunta && precisa >= LIMIAR.pergunta) acao = 'escrever';   // question aimed at You: the classic trigger
    else if (tipo === 'explicar_termo' && termo >= LIMIAR.termo && q === 'o') acao = 'escrever';
    else if (precisa >= LIMIAR.sugerir) acao = 'oferecer';
  }
  // notes: tasks, decisions and facts; questions and objections only when Jev thinks they are worth recording
  const nota = parcial ? null
    : ['tarefa_ou_prazo', 'decisao', 'dado_importante'].includes(mom.k) && (mom.p >= LIMIAR.momento || importante >= LIMIAR.nota) ? mom.k
    : ['pergunta_para_voce', 'objecao'].includes(mom.k) && importante >= LIMIAR.nota ? mom.k : null;
  return {
    q, quem_p: quem.p, momento: mom.k, momento_p: mom.p, momento_2: mom.seg,
    precisa, ajuda: aj.k, ajuda_p: aj.p, tipo, acao, termo, pergunta,
    urgencia: a.urgencia ? +(+a.urgencia.score).toFixed(2) : null,
    tom: tom.k, tom_p: tom.p, modo: modo.k, modo_p: modo.p,
    sentimento: a.sentimento ? +(+a.sentimento.score).toFixed(2) : null,
    importante, nota, dono: dono.k, dono_p: dono.p,
    respondeu: noul(a.respondeu), cobertura: cob,
    fato: (() => { const f = melhor(a.fato); const x = fatos.find((y) => y.id === f.k); return x && f.p >= LIMIAR.fato ? { id: x.id, t: x.t, p: +f.p.toFixed(2) } : null; })(),
    rascunho_serve: noul(a.rascunho_serve),
    geral: noul(a.conhecimento_geral),
  };
}

// ---------------------------------------------------------------- screen (OCR + 1 call)
export const TIPOS_TELA = {
  email: { label: 'Email', icone: '📧', criterio: 'An open email (sender, subject, body)' },
  chat: { label: 'Chat conversation', icone: '💬', criterio: 'Chat conversation or messages (WhatsApp, Slack, Teams, Instagram)' },
  codigo: { label: 'Code', icone: '🧑‍💻', criterio: 'Code editor or source code, with no highlighted error message' },
  erro: { label: 'Error', icone: '🐞', criterio: 'Error message, failure, exception, traceback or terminal with an error' },
  documento: { label: 'Document', icone: '📄', criterio: 'Text document, contract, article or PDF' },
  planilha: { label: 'Spreadsheet', icone: '📊', criterio: 'Spreadsheet or data table' },
  apresentacao: { label: 'Slide', icone: '🖼️', criterio: 'Presentation slide or dashboard with numbers and charts' },
  pagina_web: { label: 'Web page', icone: '🌐', criterio: 'Site page, store, news or search' },
  formulario: { label: 'Form', icone: '📝', criterio: 'Form or sign-up screen to fill in' },
  pouco_texto: { label: 'Little text', icone: '🫥', criterio: 'Almost no readable text (image, video, empty desktop)' },
};
export const ACOES_TELA = {
  responder_mensagem: { label: 'Draft a reply', icone: '✍️', criterio: 'Write the reply to the message or email on the screen' },
  responder_perguntas: { label: 'Answer questions', icone: '❓', criterio: 'Answer the questions or exercises shown on the screen' },
  explicar_erro: { label: 'Explain the error', icone: '🐞', criterio: 'Explain the error on the screen and how to fix it' },
  resumir: { label: 'Summarize', icone: '🧾', criterio: 'Summarize the main content of the screen (document, slide, page)' },
  explicar: { label: 'Explain', icone: '💡', criterio: 'Explain in simple words what is on the screen' },
  traduzir: { label: 'Translate', icone: '🌍', criterio: 'Translate the text on the screen, which is in another language' },
  extrair_dados: { label: 'Extract data', icone: '📌', criterio: 'List the important data on the screen (values, dates, names)' },
  nenhuma: { label: 'Nothing useful', icone: '🤫', criterio: 'There is nothing useful to do with this screen right now' },
};
export const IDIOMAS = { portugues: 'Portuguese', ingles: 'English', espanhol: 'Spanish', outro: 'Another language' };

export function perguntasTela(ctx, linhas, { temConversa = false } = {}) {
  const q = {
    tipo_tela: { type: 'choice', instructions: 'What is on the SCREEN?', criteria: mapa(TIPOS_TELA) },
    acao: { type: 'choice', instructions: `Considering that You are ${ctx.papel_voce}, which most useful help can the copilot give about this screen right now?`, criteria: mapa(ACOES_TELA) },
    vale_sugerir: { type: 'noul', instructions: 'Is it worth offering this help to You now, without being asked (does the screen have something that calls for action: message to answer, question, error, important text)?',
      criteria: { true: 'Yes, the screen calls for an action or has something important', false: 'No, the screen calls for nothing right now' } },
    idioma: { type: 'choice', instructions: 'In which language is the main text on the screen?', criteria: IDIOMAS },
    tom: { type: 'choice', instructions: 'If You are going to answer something from this screen, which tone should be used?', criteria: mapa(TONS) },
  };
  if (temConversa) q.ligada_a_conversa = { type: 'noul', instructions: 'Is the screen content related to the live conversation?', criteria: { true: 'Yes, it is related', false: 'It is not related' } };
  // Jev does not extract text, but it CHOOSES the line: so the answer greets the right person (no invented name)
  if (linhas.length >= 2) q.remetente = { type: 'choice', instructions: 'Which line on the screen shows the NAME of whoever wrote the main message (email sender or chat contact)?',
    criteria: { ...Object.fromEntries(linhas.map((l) => [l.id, `Line ${l.id}: "${l.t.slice(0, 90)}"`])), nenhuma: 'No line shows the name of whoever wrote it' } };
  for (const l of linhas) {
    q[l.id] = { type: 'noul', instructions: `Is line ${l.id} on the screen important content to help You (message, question, request, fact, error or main excerpt), and not a menu, button, header, footer or interface noise?`,
      criteria: { true: 'Yes, it is important content', false: 'No, it is interface or noise' } };
  }
  return q;
}

export function estadoTela(ctx, linhas, historico) {
  return {
    cena: 'The copilot read Your computer screen with OCR (there may be small reading errors). Each line has an id and its position on the screen: side bars and the top are usually menus, lists of other conversations and navigation.',
    voce_e: ctx.papel_voce,
    sobre_voce: ctx.texto ? ctx.texto.slice(0, 400) : 'not informed',
    linhas: Object.fromEntries(linhas.map((l) => [l.id, l.onde ? { texto: l.t, posicao: l.onde } : l.t])),
    conversa_recente: historico.length ? historico.slice(-3).map((h) => `${rotulo(h.q)}: ${h.t}`) : 'none',
  };
}

export function interpretarTela(answers, linhas) {
  const a = answers || {};
  const tipo = melhor(a.tipo_tela), acao = melhor(a.acao), idioma = melhor(a.idioma), tom = melhor(a.tom);
  const rel = {};
  for (const l of linhas) rel[l.id] = noul(a[l.id]) ?? 0;
  // in chat and email, the left column is a list of conversations or a menu: it only goes in if Jev is very sure
  const lateral = ['chat', 'email'].includes(tipo.k);
  const escolhidas = linhas.filter((l) => rel[l.id] >= (lateral && /^left/.test(l.onde || '') ? 0.9 : LIMIAR.linha)).map((l) => l.id);
  const vale = noul(a.vale_sugerir) ?? 0;
  const rem = melhor(a.remetente);
  const remetente = rem.k && rem.k !== 'nenhuma' && rem.p >= 0.35 ? (linhas.find((l) => l.id === rem.k) || {}).t || null : null;
  return {
    remetente, remetente_p: rem.p,
    tipo: tipo.k, tipo_p: tipo.p, acao: acao.k, acao_p: acao.p, acao_2: acao.seg, idioma: idioma.k, tom: tom.k,
    vale, ligada: noul(a.ligada_a_conversa), rel, escolhidas,
    oferecer: acao.k !== 'nenhuma' && tipo.k !== 'pouco_texto' && vale >= LIMIAR.telaSugerir,
  };
}

// ---------------------------------------------------------------- route (free question or ⌘↵ shortcut)
export const FONTES = {
  tela: { label: 'the screen', criterio: 'The answer depends on what is on the SCREEN right now' },
  conversa: { label: 'the conversation', criterio: 'The answer depends on the LIVE CONVERSATION' },
  contexto: { label: 'your context', criterio: 'The answer depends only on Your context (product, company, rules, prices)' },
  geral: { label: 'general knowledge', criterio: 'General knowledge: it depends neither on the screen, nor on the conversation, nor on the context' },
};
export const FORMATOS = {
  frase: { label: 'sentence to say aloud', criterio: 'A short sentence for You to say out loud' },
  topicos: { label: 'bullet points', criterio: 'Short bullet points' },
  texto: { label: 'text to send', criterio: 'A text ready to send (message or email)' },
  passos: { label: 'step by step', criterio: 'Step by step' },
};
export const TAMANHOS = ['1 sentence', 'up to 3 sentences', 'up to 5 bullet points', 'text of up to 120 words'];

export function perguntasRota({ atalho = false, temTela = false } = {}) {
  const fontes = temTela ? FONTES : Object.fromEntries(Object.entries(FONTES).filter(([k]) => k !== 'tela'));
  const q = {
    fonte: { type: 'choice', instructions: atalho ? 'You pressed the help shortcut without typing anything. What are You most likely needing help with right now?' : 'Where does the answer to Your QUESTION come from?', criteria: mapa(fontes) },
    formato: { type: 'choice', instructions: 'In which format does the answer help the most?', criteria: mapa(FORMATOS) },
    tamanho: { type: 'score', instructions: 'What is the ideal size of the answer?', criteria: TAMANHOS.map((t, i) => ['Minimum', 'Short', 'Medium', 'Long'][i] + ': ' + t) },
    idioma: { type: 'choice', instructions: 'In which language should it answer?', criteria: { portugues: 'Portuguese', ingles: 'English (the question asks for it or is in English)', espanhol: 'Spanish (the question asks for it or is in Spanish)' } },
    tom: { type: 'choice', instructions: 'Which tone should be used?', criteria: mapa(TONS) },
  };
  return q;
}

export function estadoRota(ctx, { pergunta, atalho, tela, historico }) {
  return {
    cena: atalho ? 'You pressed ⌘↵ (help now) in the copilot, without typing a question.' : 'You typed a question for the copilot.',
    pergunta: atalho ? '(none: help shortcut)' : pergunta,
    voce_e: ctx.papel_voce,
    sobre_voce: ctx.texto ? ctx.texto.slice(0, 400) : 'not informed',
    tela: tela ? { tipo: tela.tipo, ha_quanto_tempo_s: tela.idade_s, trecho: tela.trecho } : 'no shared screen',
    conversa_recente: historico.length ? historico.slice(-4).map((h) => `${rotulo(h.q)}: ${h.t}`) : 'none',
  };
}

export function interpretarRota(answers, { temTela }) {
  const a = answers || {};
  const fonte = melhor(a.fonte), formato = melhor(a.formato), idioma = melhor(a.idioma), tom = melhor(a.tom);
  const tam = a.tamanho ? Math.max(0, Math.min(3, Math.round(+a.tamanho.score))) : 1;
  return { fonte: fonte.k === 'tela' && !temTela ? 'conversa' : fonte.k, fonte_p: fonte.p, formato: formato.k, tamanho: tam, idioma: idioma.k, tom: tom.k };
}

// ---------------------------------------------------------------- text model prompts
// Fixed structure for the llama.cpp cache: [system + context] [conversation, only appends] [REQUEST changes]
export function sistema(ctx) {
  return [
    'You are Mini Cluely, a discreet copilot that follows the user’s screen and conversation ("You") and whispers short help, ready to use.',
    'Rules: write in Brazilian Portuguese, unless the REQUEST says another language. Go straight to the point: no introduction, no repeating the question, no explaining what you are about to do.',
    'Use only facts from YOUR CONTEXT, from the conversation or from the screen. Never invent prices, deadlines, numbers, names or promises; if a fact is missing, write "Confirm: ..." with what is missing.',
    'Do not do math or estimates: quote numbers exactly as they appear. Do not promise anything You have not said you would do.',
    'Format: plain text. In lists, one line per item starting with "• ". No bold, no headings, no markdown.',
    'The conversation comes from an automatic transcript: understand English technical terms from context and spell them correctly (e.g. prompt, tokens, fine-tuning).',
    ...(ctx.termos && ctx.termos.length ? [`Terms You use: ${ctx.termos.join(', ')}.`] : []),
    '',
    `YOUR CONTEXT (${ctx.papel_voce}; the other person is ${ctx.papel_outro}):`,
    ctx.texto || '(no context informed)',
  ].join('\n');
}

// Conversation window sent to the model: it starts on multiples of 10 utterances, so the prefix rarely changes (cache).
export function janela(historico) {
  const n = historico.length;
  const ini = n > 20 ? Math.floor((n - 11) / 10) * 10 : 0;
  return historico.slice(ini);
}
export const prefixoConversa = (historico) => 'LIVE CONVERSATION (the last utterance is the most recent):\n' + (janela(historico).map((h) => `${rotulo(h.q)}: ${h.t}`).join('\n') || '(no utterances yet)');

export const LIMITE_TOKENS = { responder: 110, contornar: 110, explicar_termo: 130, seguir: 100, perguntas: 120, resumo: 300, email: 210, tela: 230, livre: [70, 120, 180, 240] };

export function pedidoConversa(tipo, d) {
  const tom = TONS[d.tom] ? TONS[d.tom].label : 'direct';
  // in the automatic answer the triggering utterance is the last line of the conversation (already cached); on a later click, we quote it
  const alvo = d.fala ? `this utterance from the other person: "${d.fala}"` : 'the last utterance from the other person';
  const fato = d.fato ? ` Use this fact from the context (chosen by Jev): "${d.fato}".` : '';
  const falando = d.parcial ? ' The person is still speaking: answer to what has been said so far.' : '';
  switch (tipo) {
    case 'responder': return `REQUEST: Suggest Your answer to ${alvo}: at most 2 short sentences, ${tom} tone, to say out loud, no bullets.${fato}${falando}`;
    case 'contornar': return `REQUEST: Suggest how You acknowledge and handle the objection to ${alvo}: acknowledge the concern and offer 1 condition or benefit from the context, without doing math. At most 2 short sentences, ${tom} tone, to say out loud, no bullets.${fato}${falando}`;
    case 'explicar_termo': return `REQUEST: Explain the acronyms or technical terms in ${alvo}: one line per term, "• TERM: short explanation", with the number from the context if there is one.`;
    case 'seguir': return `REQUEST: Suggest Your next utterance to move the conversation forward: at most 2 short sentences, ${tom} tone, no bullets.`;
    case 'perguntas': return `REQUEST: Suggest 3 short questions You can ask now to move the conversation forward${d.lacunas && d.lacunas.length ? `, prioritizing what has not been mentioned yet: ${d.lacunas.join(', ')}` : ''}. One per line, starting with "• ".`;
    case 'resumo': return `REQUEST: Summarize the conversation so far in up to 4 short bullet points ("• "). Then write "Next steps:" and list the agreed tasks with the owner ("• You: ..." or "• ${d.outro || 'The other person'}: ...").${d.notas && d.notas.length ? ` Notes marked by Jev: ${d.notas.join(' | ')}` : ''}`;
    case 'email': return `REQUEST: Write a short follow-up email from You to ${d.outro || 'the other person'}: thank them, list the agreed points and the next step. Maximum of 110 words. First line: "Subject: ...".`;
    default: return 'REQUEST: Help You with the conversation, in at most 2 sentences.';
  }
}

export const prefixoTela = (linhas, remetente) => (remetente ? `WHO WROTE IT (line chosen by Jev): ${remetente}\n` : '') + 'YOUR SCREEN (text read by OCR; only the lines Jev marked as important, in order):\n' + linhas.join('\n');

export function pedidoTela(acao, d) {
  const tom = TONS[d.tom] ? TONS[d.tom].label : 'direct';
  const conversa = d.conversa && d.conversa.length ? `\nRECENT CONVERSATION:\n${d.conversa.join('\n')}\n` : '';
  const txt = {
    responder_mensagem: `REQUEST: Write the message You will send in reply: start with "Hi, " and the first name of WHO WROTE IT (if there is no name, just "Hi!"), answer each question in 1 sentence with the facts from the context and close with 1 short sentence. ${tom} tone. Do not comment on what you are doing. Maximum of 110 words.`,
    responder_perguntas: 'REQUEST: Answer the questions on the screen, one per line ("• "), with the facts from the context.',
    explicar_erro: 'REQUEST: Explain the error in 3 short bullet points ("• Error: …", "• Cause: …", "• How to fix: …"). Do not invent numbers: for a value that is not on the screen, write VALUE.',
    resumir: 'REQUEST: Summarize the screen in up to 4 short bullet points ("• ") and end with 1 smart question You can ask about it.',
    explicar: 'REQUEST: Explain in up to 3 simple sentences what is on the screen.',
    traduzir: 'REQUEST: Translate the main text on the screen into Portuguese.',
    extrair_dados: 'REQUEST: List the important data on the screen (values, dates, names), one per line ("• ").',
    nenhuma: 'REQUEST: Say in 1 sentence what is useful on this screen.',
  }[acao] || 'REQUEST: Explain in up to 3 simple sentences what is on the screen.';
  return conversa + txt;
}

export function pedidoLivre(pergunta, r) {
  const fmt = FORMATOS[r.formato] ? FORMATOS[r.formato].label : 'bullet points';
  const tam = TAMANHOS[r.tamanho] || TAMANHOS[1];
  const lingua = r.idioma === 'ingles' ? ' Answer in English.' : r.idioma === 'espanhol' ? ' Answer in Spanish.' : '';
  // without this rule, with the fact missing the 4B model made things up ("30-day deadline"); with it, 3/3 ask to confirm (measured)
  const regra = r.fonte === 'geral' ? '' : ' Use only what is in YOUR CONTEXT, in the conversation or on the screen. If the answer is not there, do not invent: say it is not there and write "Confirm: …" with the missing fact.';
  return `REQUEST: Answer Your question: "${pergunta}". Format: ${fmt}, ${tam}.${lingua}${regra}`;
}
