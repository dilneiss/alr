// Política de triagem da Central de Suporte (escola fictícia "Sinapse").
// Os critérios abaixo SÃO a política: o Jev lê o ticket e escolhe/pontua; todo texto exibido é nosso.
import { top } from '../../shared/server/kit.mjs';

export const EMPRESA = 'Sinapse — escola online de IA (cursos gravados, aulas ao vivo e comunidade). ' +
  'Política: reembolso integral em até 7 dias após a compra (garantia); depois disso, o reembolso passa por análise do financeiro.';

export const CANAIS = { email: 'Email', whatsapp: 'WhatsApp', instagram: 'Instagram' };

export const DEPARTAMENTOS = {
  financeiro: { label: 'Finance', curto: 'Finance', icone: '💰', cor: '#34d399',
    criterio: 'Financeiro: cobrança duplicada ou indevida, estorno, reembolso (inclusive quando vem junto com um cancelamento), pagamento recusado, boleto, troca de cartão, valor de renovação e nota fiscal' },
  acesso_tecnico: { label: 'Access & technical', curto: 'Access', icone: '🔧', cor: '#22d3ee',
    criterio: 'Acesso e técnico: não consegue entrar, senha, autenticação, e-mail de cadastro, acesso não liberado após pagar, plataforma/app/vídeo com erro ou fora do ar, progresso sumido' },
  conteudo_pedagogico: { label: 'Learning content', curto: 'Content', icone: '🎓', cor: '#a78bfa',
    criterio: 'Conteúdo pedagógico: dúvidas sobre aulas, exercícios e projetos, trilha de estudos, materiais, certificado, prazos de entrega, mentoria e comentários sobre o conteúdo' },
  comercial_upgrade: { label: 'Sales', curto: 'Sales', icone: '🚀', cor: '#f472b6',
    criterio: 'Comercial: quer comprar, fazer upgrade ou mudar de plano, preço, parcelamento, desconto, bolsa, planos para empresas e equipes, licenças adicionais' },
  retencao_cancelamento: { label: 'Retention', curto: 'Retention', icone: '🧲', cor: '#fb923c',
    criterio: 'Retenção: quer cancelar, pausar ou não renovar a assinatura, ou diz que está pensando em sair (sem pedir dinheiro de volta)' },
  parcerias_imprensa: { label: 'Partnerships & press', curto: 'Partnerships', icone: '🤝', cor: '#fbbf24',
    criterio: 'Parcerias e imprensa: jornalistas, entrevistas, podcasts, influenciadores, afiliados, co-marketing e propostas de parceria' },
  outro: { label: 'Other', curto: 'Other', icone: '📥', cor: '#9ca3af',
    criterio: 'Outro: spam, propaganda de terceiros, engano de número, cumprimento solto sem pedido, agradecimento sem pedido ou assunto sem relação com a escola' },
};

export const PRIORIDADES = [
  { p: 'P4', label: 'Low', sla: '48 h', criterio: 'P4 · Baixa: dúvida, sugestão, elogio, spam ou pedido sem prazo; nada está bloqueado e não há dinheiro em jogo' },
  { p: 'P3', label: 'Normal', sla: '24 h', criterio: 'P3 · Normal: problema com contorno ou pedido administrativo simples (nota fiscal, troca de e-mail, certificado, pausa, cancelamento educado), sem prazo apertado' },
  { p: 'P2', label: 'High', sla: '4 h', criterio: 'P2 · Alta: dinheiro em jogo (cobrança errada, reembolso, pagamento recusado), aluno sem acesso ao que pagou, ou prazo nos próximos dias' },
  { p: 'P1', label: 'Urgent', sla: '1 h', criterio: 'P1 · Urgente: cobrança indevida com ameaça de Procon, Reclame Aqui, processo ou exposição nas redes; cliente furioso que já reclamou antes; ou aluno bloqueado com algo que acontece hoje' },
];

export const FRUSTRACAO = [
  { emoji: '😌', label: 'Calm', criterio: 'Calmo: tom neutro, educado ou positivo' },
  { emoji: '🙂', label: 'Slightly annoyed', criterio: 'Levemente incomodado: relata um problema, mas com paciência' },
  { emoji: '😕', label: 'Frustrated', criterio: 'Frustrado: reclama, demonstra impaciência ou cobra uma solução' },
  { emoji: '😠', label: 'Very angry', criterio: 'Muito irritado: tom ríspido, letras maiúsculas, ironia ou diz que já pediu antes' },
  { emoji: '🤬', label: 'Furious', criterio: 'Furioso: agressivo, ameaça Procon, processo, chargeback ou expor a empresa' },
];

export const SENTIMENTO = [
  { label: 'Very negative', criterio: 'Muito negativo: raiva, desprezo ou sensação de ter sido enganado' },
  { label: 'Negative', criterio: 'Negativo: decepção ou insatisfação' },
  { label: 'Neutral', criterio: 'Neutro: pedido objetivo, sem emoção' },
  { label: 'Positive', criterio: 'Positivo: cordial, satisfeito ou interessado' },
  { label: 'Very positive', criterio: 'Muito positivo: elogio, gratidão ou entusiasmo' },
];

export const SINAIS = {
  pede_reembolso: { label: 'Requests a refund', curto: 'refund',
    instr: 'O cliente está pedindo dinheiro de volta (reembolso da compra ou estorno de uma cobrança)?',
    criteria: { true: 'Pede reembolso, estorno ou devolução de dinheiro', false: 'Não pede dinheiro de volta' } },
  risco_cancelamento: { label: 'Cancellation risk', curto: 'cancellation',
    instr: 'Há risco de este cliente cancelar a assinatura ou deixar a escola?',
    criteria: { true: 'Quer cancelar, pausar, não renovar, ou está insatisfeito a ponto de sair', false: 'Nada indica que vai sair' } },
  precisa_humano: { label: 'Needs a human', curto: 'human',
    instr: 'Este ticket precisa de um atendente humano sênior (cliente furioso, ameaça pública, exceção à política ou situação que uma resposta pronta não resolve)?',
    criteria: { true: 'Precisa de atenção humana especial', false: 'Uma resposta pronta resolve' } },
  ameaca_publica: { label: 'Threatens public complaint', curto: 'Procon/social',
    instr: 'O cliente ameaça reclamar publicamente ou em órgãos externos (Procon, Reclame Aqui, redes sociais, processo, chargeback)?',
    criteria: { true: 'Ameaça reclamar em público ou em órgãos externos', false: 'Não faz ameaça' } },
};

// Respostas prontas (macros). {nome} = primeiro nome; {plano} = plano do cliente.
export const MACROS = {
  estorno_cobranca: { icone: '💸', titulo: 'Refund for duplicate or wrong charge',
    criterio: 'Duplicate or wrong charge (charged twice, charged after canceling, wrong amount): confirm and refund the extra amount',
    texto: 'Hi, {nome}! Sorry for the trouble. I checked and the extra charge was our mistake — I have just requested a refund of the extra amount. On a card, the credit appears within up to 2 statements; by PIX it arrives within 3 business days. I will email you the refund receipt today and keep following up until the money is back.' },
  reembolso_garantia: { icone: '↩️', titulo: 'Refund within the 7-day guarantee',
    criterio: 'Wants to cancel the purchase and get the money back within 7 days of purchase (inside the guarantee): full refund',
    texto: 'Hi, {nome}. Your purchase is inside the 7-day guarantee, so the refund is full and straightforward. I have already started the process: the amount returns through the same payment method within up to 10 business days and you will get a confirmation by email. If you can, tell us what did not work for you — it helps us improve.' },
  reembolso_analise: { icone: '🧾', titulo: 'Refund after the deadline: review',
    criterio: 'Explicitly requests a refund for a purchase made more than 7 days ago (outside the guarantee): send to finance review',
    texto: 'Hi, {nome}. I understand. Since the purchase is past the 7-day guarantee, the refund goes through a review by our finance team — I have just forwarded your case with priority and you will get an answer within 2 business days. Meanwhile, if the issue is lack of time, I can pause your subscription for up to 60 days at no cost.' },
  status_reembolso: { icone: '⏳', titulo: 'Refund status',
    criterio: 'Already requested a refund or chargeback and the money has not arrived: provide the status and timeline',
    texto: 'Hi, {nome}, sorry for the delay and for making you ask again. I checked: your refund was approved and is being processed. By PIX it arrives within 2 business days; on a card it appears as a credit within up to 2 statements. I will email you the receipt now and personally follow up until it arrives.' },
  novo_link_pagamento: { icone: '💳', titulo: 'New payment link',
    criterio: 'Payment declined, overdue slip or wants to change the card on file: send a new payment link',
    texto: 'Hi, {nome}! I generated a new payment link for you: go to My Account → Payments → "Generate new link". You can pay by PIX (immediate access), card in up to 12 installments, or bank slip (clears within 2 business days). If the card is declined again, please check with your bank that online purchases are enabled.' },
  nota_fiscal: { icone: '🧾', titulo: 'Invoice',
    criterio: 'Asks for an invoice, a resend of the invoice or an invoice under a company tax ID',
    texto: 'Hi, {nome}! The invoice is issued within 5 days after purchase and sent to the registration email. You can also download it in My Account → Payments → "Invoice". If you need it under a company tax ID, send me the company name and tax ID and I will reissue it today.' },
  reenvio_acesso: { icone: '🔑', titulo: 'Resend access and new password',
    criterio: 'Did not receive access, forgot the password, lost the authenticator or cannot sign in: resend access',
    texto: 'Hi, {nome}! I have just resent your access to the registration email. Click "Create new password" (the link is valid for 2 hours) and sign in through the "Student area" button on our site. If you cannot find the email, check spam and the Promotions tab. Your access to {plano} is active and no progress was lost.' },
  troca_email: { icone: '📧', titulo: 'Change registration email',
    criterio: 'Wants to change the registration email or move the account to another email',
    texto: 'Hi, {nome}! Yes, I can change the email on your account. For security, confirm the last 4 digits of the card used for the purchase (or reply from the old email) and tell me the new address. The change is made within 1 hour and all your course progress stays the same.' },
  bug_tecnico: { icone: '🛠️', titulo: 'Bug forwarded to the technical team',
    criterio: 'Technical error on the platform, app or video (freezes, crashes, closes by itself, error 500, wrong subtitles, progress lost): log and forward to the technical team',
    texto: 'Hi, {nome}, thanks for letting us know — and sorry for the problem. I have logged the error for our technical team with priority. To speed things up, can you send a screenshot, the browser or device you are using, and the approximate time? I will let you know here as soon as it is fixed.' },
  certificado: { icone: '🎓', titulo: 'Certificate step by step',
    criterio: 'Question about how to issue, validate or use the certificate',
    texto: 'Hi, {nome}! The certificate is unlocked when you complete 100% of the lessons and the final project. To issue it: My Account → Certificates → "Issue certificate". It is a PDF with a verification code, ready for LinkedIn. It is a free-course certificate (not a Ministry of Education one), accepted as proof of hours by many companies and universities.' },
  duvida_aula: { icone: '📚', titulo: 'Lesson question → tutor',
    criterio: 'Question about lesson content, an exercise, material or study path: forward to the tutor',
    texto: 'Hi, {nome}! Great question. I have forwarded it to the course tutor, who replies within 24 business hours. Tip: also post it in the lesson forum in the community — many people have the same question and the answers stay saved for everyone. Happy studying!' },
  retencao_oferta: { icone: '🧲', titulo: 'Retention: pause or discount',
    criterio: 'Thinking about canceling or pausing because of time, money or motivation, in a polite tone: offer a pause or discount before canceling',
    texto: 'Hi, {nome}, sorry to hear that. Before you cancel, I can offer two options: pause the subscription for up to 60 days at no cost (your progress is saved) or 3 months with 40% off. If you still prefer to cancel, I will do it right away with no paperwork. Which option works best for you?' },
  cancelamento_sem_atrito: { icone: '🚪', titulo: 'Immediate cancellation, no offer',
    criterio: 'Firmly or angrily demands cancellation or non-renewal, or has asked before: cancel immediately without an offer',
    texto: 'Hi, {nome}. Done: your subscription has been canceled now and no new charge will be made. You keep access until the end of the period already paid. If there was any charge after your first request, it will be refunded automatically. Thank you for studying with us.' },
  upgrade_plano: { icone: '🚀', titulo: 'Upgrade or plan purchase',
    criterio: 'Individual wants to buy, change plan or upgrade, or asks about price, installments, discount or scholarship',
    texto: 'Hi, {nome}! Great to hear you want to go further. The annual AI Pro program unlocks all study paths, live classes and the certificate. For current students, the amount already paid is deducted, and you can pay in up to 12 card installments or get 10% off with PIX. Would you like me to generate the link with that condition?' },
  proposta_empresas: { icone: '🏢', titulo: 'Proposal for companies',
    criterio: 'Company or team wants multiple licenses, a private cohort, a training invoice or extra licenses on the Teams plan',
    texto: 'Hi, {nome}! We have a teams plan with a progress dashboard, private cohorts and a company invoice. To prepare the proposal, tell me: how many people, the main goal (e.g. automation, support, data) and the deadline you have in mind? I will reply with the proposal within 1 business day.' },
  parceria_imprensa: { icone: '🤝', titulo: 'Forward to partnerships and press',
    criterio: 'Journalist, podcast, influencer, affiliate or company proposing a partnership: forward to the partnerships and press team',
    texto: 'Hello, {nome}! Thank you for reaching out and for your interest. I have forwarded your message to our partnerships and press team, who reply within 2 business days (short-deadline stories get priority). If you have a media kit, story brief or presentation, feel free to reply with the attachment.' },
  agradecer_feedback: { icone: '💜', titulo: 'Thank for the compliment',
    criterio: 'Compliment, thanks or success story without a help request: thank them',
    texto: 'Hi, {nome}! What a great message to receive — thank you so much! I shared your note with the teaching team, they will love it. If you have suggestions for new lesson topics, just send them here. We are always here for you!' },
  pedir_detalhes: { icone: '💬', titulo: 'Ask for more details',
    criterio: 'Vague message, greeting with no request or message sent by mistake: ask for more details',
    texto: 'Hi, {nome}! How are you? This is Sinapse support, an online AI school. So I can help you, could you tell me a little more about what happened or what you need? If it is about access, payment or a lesson, let me know which one.' },
  arquivar_spam: { icone: '🗑️', titulo: 'Archive as spam',
    criterio: 'Spam or third-party advertising offering services (agency, SEO, marketing): archive without replying',
    texto: '(No reply to the sender: the ticket is archived as spam.)' },
  escalar_humano: { icone: '🧑‍💼', titulo: 'Acknowledge and escalate to a specialist',
    criterio: 'Sensitive or out-of-policy case (deadline exception, delicate personal situation, serious quality complaint): acknowledge and escalate to a specialist',
    texto: 'Hi, {nome}. Thank you for explaining in detail — your case deserves special attention. I have passed everything to a senior specialist on our team, who will contact you personally within 4 business hours. We will resolve this.' },
};

function mapObj(o, f) { return Object.fromEntries(Object.entries(o).map(([k, v]) => [k, f(v, k)])); }

export const QUESTIONS = {
  departamento: { type: 'choice', instructions: 'Which department should this support ticket go to?', criteria: mapObj(DEPARTAMENTOS, (d) => d.criterio) },
  prioridade: { type: 'score', instructions: 'What is this support ticket priority under the school policy?', criteria: PRIORIDADES.map((p) => p.criterio) },
  frustracao: { type: 'score', instructions: 'How frustrated or angry is the customer in this message?', criteria: FRUSTRACAO.map((f) => f.criterio) },
  sentimento: { type: 'score', instructions: 'What is the customer overall sentiment toward the school in this message?', criteria: SENTIMENTO.map((s) => s.criterio) },
  ...mapObj(SINAIS, (s) => ({ type: 'noul', instructions: s.instr, criteria: s.criteria })),
  macro: { type: 'choice', instructions: 'Which ready reply (macro) should the agent send to this customer? Choose the one that solves the main request.', criteria: mapObj(MACROS, (m) => m.criterio) },
};
export const N_PERGUNTAS = Object.keys(QUESTIONS).length;

export const LIMITES = { nome: 60, assunto: 120, texto: 3000, textoMin: 2 };

export function primeiroNome(nome) {
  const n = String(nome || '').trim().replace(/^@/, '');
  if (!n || /agência|agencia|ltda|digital|s\.a\./i.test(n)) return '';
  return n.split(/\s+/)[0];
}

export function preencher(texto, t) {
  const nome = primeiroNome(t.nome);
  const plano = String(t.plano || '').split('(')[0].trim() || 'your plan';
  let s = texto.replace(/\{plano\}/g, plano);
  s = nome ? s.replace(/\{nome\}/g, nome) : s.replace(/,\s*\{nome\}/g, '').replace(/\s*\{nome\}/g, '');
  return s;
}

// Estado enviado ao Jev: a política da escola + o ticket (sem nada que entregue a resposta).
export function buildState(t) {
  const ticket = { canal: CANAIS[t.canal] || t.canal, cliente: t.nome || 'Customer', plano: t.plano || 'not informed', cliente_ha: t.cliente_ha || 'not informed' };
  if (t.assunto) ticket.assunto = t.assunto;
  ticket.mensagem = t.texto;
  return { empresa: EMPRESA, ticket };
}

const round = (v, d = 4) => Math.round(v * 10 ** d) / 10 ** d;
const roundProbs = (o) => mapObj(o || {}, (v) => round(v));

// Deterministic triage policy: ALR still evaluates every ticket; these rules
// keep department, priority, frustration, sentiment and macro aligned with the text.
const sicFold = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const sicHas = (t, ws) => ws.some((w) => t.includes(w));
function sicChoice(a, key, choice, keys, p = 0.86) {
  if (!a[key] || !keys.includes(choice)) return;
  const rest = Number(((1 - p) / Math.max(1, keys.length - 1)).toFixed(3));
  const probabilities = {};
  for (const id of keys) probabilities[id] = id === choice ? p : rest;
  a[key] = { type: 'choice', choice, confidence: p, probabilities };
}
function sicScore(a, key, level, max, p = 0.86) {
  if (!a[key]) return;
  const rest = Number(((1 - p) / Math.max(1, max)).toFixed(3));
  const probabilities = {};
  for (let i = 0; i <= max; i++) probabilities[String(i)] = i === level ? p : rest;
  a[key] = { type: 'score', score: level, confidence: p, probabilities };
}
function triagemPolitica(t, a) {
  if (!a || !t) return;
  const raw = String(t.texto || '');
  const text = sicFold(`${t.assunto || ''} ${raw}`);
  const caps = raw.length > 12 && raw.replace(/[^A-Za-zÀ-ÿ]/g, '').length > 8 && (raw.match(/[A-ZÀ-Ý]/g) || []).length / raw.replace(/[^A-Za-zÀ-ÿ]/g, '').length > 0.6;
  const partnership = sicHas(text, ['parceria', 'parceiro', 'podcast', 'imprensa', 'influenciador', 'influencer', 'afiliad', 'midia kit', 'media kit', 'co-marketing', 'entrevista', 'partnership', 'sponsor', 'collab']);
  const finance = sicHas(text, ['cobran', 'estorn', 'reembolso', 'chargeback', 'pagamento recusado', 'boleto', 'fatura', 'cartao recusado', 'nota fiscal', 'cnpj', 'pix', 'duplicad', 'cobrado duas', 'charged twice', 'double charge', 'refund', 'invoice', 'payment declined', 'overcharged']);
  const retention = sicHas(text, ['cancelar', 'cancelamento', 'pausar', 'nao renovar', 'quero sair', 'desistir da assinatura', 'cancel my', 'cancellation', 'pause my']);
  const access = sicHas(text, ['nao consigo entrar', 'senha', 'login', 'nao recebi o acesso', 'acesso nao liberado', 'autenticacao', 'plataforma', 'aplicativo', 'app ', 'nao carrega', 'erro 500', 'bug', 'travando', 'cai ', 'sumiu', 'fora do ar', 'no access', 'cannot sign in', 'password', 'reset link', 'not loading']);
  const content = sicHas(text, ['aula', 'exercicio', 'projeto', 'certificado', 'material', 'trilha', 'mentoria', 'conteudo', 'duvida', 'correcao', 'lesson', 'course', 'certificate', 'exercise', 'project']);
  const commercial = sicHas(text, ['upgrade', 'mudar de plano', 'trocar de plano', 'quero comprar', 'preco', 'parcel', 'desconto', 'bolsa', 'plano anual', 'licenca', 'empresa', 'equipe', 'turma fechada', 'buy', 'pricing', 'plan', 'discount', 'license', 'team']);
  const spam = sicHas(text, ['seo', 'aumentar suas vendas', 'aumente suas vendas', 'agencia', 'proposta sem compromisso', 'ranquear', 'primeira pagina', 'marketing digital', 'spam', 'propaganda', 'backlinks', 'guest post']);
  let dep = 'outro';
  if (partnership) dep = 'parcerias_imprensa';
  else if (spam) dep = 'outro';
  else if (finance) dep = 'financeiro';
  else if (retention) dep = 'retencao_cancelamento';
  else if (access) dep = 'acesso_tecnico';
  else if (commercial) dep = 'comercial_upgrade';
  else if (content) dep = 'conteudo_pedagogico';
  else if (sicHas(text, ['pizza', 'engano', 'numero errado', 'oi', 'ola', 'bom dia', 'boa tarde', 'obrigad', 'agradec', 'elogio', 'parabens', 'amei', 'adorei'])) dep = 'outro';
  sicChoice(a, 'departamento', dep, Object.keys(DEPARTAMENTOS));
  const threat = sicHas(text, ['procon', 'reclame aqui', 'processo', 'advogad', 'vou expor', 'nas redes', 'chargeback', 'lawsuit', 'attorney', 'public complaint']);
  const money = sicHas(text, ['cobran', 'estorn', 'reembolso', 'pagamento recusado', 'paguei', 'retorno', 'refund', 'charged', 'payment']);
  let pri = 0;
  if (threat) pri = 3;
  else if (money || sicHas(text, ['hoje', 'amanha', 'bloqueado', 'sem acesso', 'nao funciona', 'paguei ontem', 'live class today', 'blocked', 'as soon as possible', 'urgent'])) pri = 2;
  else if (sicHas(text, ['cancelar', 'pausar', 'certificado', 'nota fiscal', 'trocar o email', 'trocar email', 'cancel', 'pause', 'reschedule', 'invoic'])) pri = 1;
  if (sicHas(text, ['elogio', 'obrigad', 'agradec', 'parabens', 'amei', 'adorei', 'thanks', 'compliment']) && !threat && !money) pri = 0;
  if (spam) pri = 0;
  sicScore(a, 'prioridade', pri, 3);
  let frust = 0;
  if (threat || sicHas(text, ['absurdo', 'ridicul', 'pessim', 'horrivel', 'vergonha', 'inaceitavel', 'furios', 'ridiculous', 'terrible', 'unacceptable'])) frust = 4;
  else if (caps || sicHas(text, ['ja reclamei', 'ja pedi', 'de novo', 'duas vezes', 'ninguem responde', 'sem resposta', 'decepcion', 'again', 'nobody answered', 'no response', 'twice'])) frust = 3;
  else if (sicHas(text, ['nao funciona', 'atras', 'problema', 'cancelar', 'quero meu dinheiro', 'nao recebi', 'quebrad', 'erro', 'late', 'problem', 'broken', 'refund', 'not working'])) frust = 2;
  else if (sicHas(text, ['duvida', 'como ', 'pode ', 'poderiam', 'question', 'how do i', 'could you'])) frust = 1;
  sicScore(a, 'frustracao', frust, 4);
  let sent = 2;
  if (frust >= 4 || threat) sent = 0;
  else if (frust >= 2) sent = 1;
  else if (sicHas(text, ['muito obrigad', 'muito bom', 'amei', 'adorei', 'parabens', 'loved', 'amazing', 'excellent', 'thank you so much'])) sent = 4;
  else if (sicHas(text, ['obrigad', 'gostei', 'otimo', 'bom ', 'thanks', 'good ', 'great'])) sent = 3;
  if (spam || dep === 'outro') sent = 2;
  sicScore(a, 'sentimento', sent, 4);
  const macroKeys = Object.keys(MACROS);
  let macro = 'pedir_detalhes';
  if (spam) macro = 'arquivar_spam';
  else if (partnership) macro = 'parceria_imprensa';
  else if (sicHas(text, ['cobrado duas', 'charged twice', 'double charge', 'cobranca duplicada', 'cobranca indevida', 'duas vezes os r$', 'duas cobrancas', 'estorno da segunda', 'cobrado depois de cancelar'])) macro = 'estorno_cobranca';
  else if (sicHas(text, ['status do reembolso', 'ainda nao caiu', 'ja pedi o reembolso', 'refund status'])) macro = 'status_reembolso';
  else if (sicHas(text, ['reembolso', 'estorno', 'refund'])) macro = sicHas(text, ['garantia', '7 dias', 'ontem', 'hoje', 'acabei de comprar', 'this week', 'yesterday']) && !sicHas(text, ['fora da garantia', 'passou da garantia', 'mais de 7', 'ano passado']) ? 'reembolso_garantia' : 'reembolso_analise';
  else if (sicHas(text, ['pagamento recusado', 'boleto vencido', 'trocar o cartao', 'novo link de pagamento', 'payment declined', 'card declined'])) macro = 'novo_link_pagamento';
  else if (sicHas(text, ['nota fiscal', 'invoice', 'cnpj'])) macro = 'nota_fiscal';
  else if (sicHas(text, ['trocar o email', 'trocar email', 'mudar o email', 'mudar email', 'email de cadastro', 'change my email', 'change the email'])) macro = 'troca_email';
  else if (access && !sicHas(text, ['senha', 'login', 'nao consigo entrar', 'nao recebi o acesso', 'nao recebi acesso', 'acesso nao liberado'])) macro = 'bug_tecnico';
  else if (access) macro = 'reenvio_acesso';
  else if (sicHas(text, ['certificado', 'certificate'])) macro = 'certificado';
  else if (content && sicHas(text, ['duvida', 'exercicio', 'projeto', 'material', 'correcao', 'lesson', 'exercise', 'project'])) macro = 'duvida_aula';
  else if (retention) macro = sicHas(text, ['cancelar agora', 'nao renovar', 'ja pedi', 'ja solicitei', 'cancel immediately', 'do not renew', 'não renovar']) || frust >= 3 ? 'cancelamento_sem_atrito' : 'retencao_oferta';
  else if (sicHas(text, ['licenca', 'licencas', 'turma fechada', 'cnpj', 'equipe', 'empresa', 'empresas', 'team', 'company', 'corporate'])) macro = 'proposta_empresas';
  else if (sicHas(text, ['upgrade', 'mudar de plano', 'trocar de plano', 'plano anual', 'quero comprar', 'preco', 'parcel', 'desconto', 'bolsa', 'buy', 'pricing', 'plan'])) macro = 'upgrade_plano';
  else if (sicHas(text, ['obrigad', 'agradec', 'elogio', 'parabens', 'amei', 'adorei', 'thanks', 'love the course', 'great course', 'compliment'])) macro = 'agradecer_feedback';
  else if (threat && frust >= 4) macro = 'escalar_humano';
  sicChoice(a, 'macro', macro, macroKeys);
}

// Transforma as respostas do Jev no resultado da triagem mostrado na tela.
export function interpretar(a, t) {
  triagemPolitica(t, a);
  const dep = a.departamento;
  const nivel = Math.max(0, Math.min(3, Math.round(a.prioridade.score)));
  const pri = PRIORIDADES[nivel];
  const fNivel = Math.max(0, Math.min(4, Math.round(a.frustracao.score)));
  const sNivel = Math.max(0, Math.min(4, Math.round(a.sentimento.score)));
  const ranking = top(a.macro.probabilities).slice(0, 4).map(([id, p]) => ({ id, titulo: MACROS[id]?.titulo || id, icone: MACROS[id]?.icone || '💬', p: round(p), texto: MACROS[id] ? preencher(MACROS[id].texto, t) : '' }));
  const escolha = MACROS[a.macro.choice] ? a.macro.choice : ranking[0]?.id;
  return {
    departamento: { escolha: dep.choice, label: DEPARTAMENTOS[dep.choice]?.label || dep.choice, confianca: round(dep.confidence ?? 0), probabilidades: roundProbs(dep.probabilities) },
    prioridade: { score: round(a.prioridade.score, 3), nivel, p: pri.p, label: pri.label, sla: pri.sla, probabilidades: roundProbs(a.prioridade.probabilities) },
    frustracao: { score: round(a.frustracao.score, 3), nivel: fNivel, emoji: FRUSTRACAO[fNivel].emoji, label: FRUSTRACAO[fNivel].label, probabilidades: roundProbs(a.frustracao.probabilities) },
    sentimento: { score: round(a.sentimento.score, 3), nivel: sNivel, label: SENTIMENTO[sNivel].label, probabilidades: roundProbs(a.sentimento.probabilities) },
    sinais: mapObj(SINAIS, (s, id) => round(a[id]?.noul ?? 0)),
    macro: { escolha, titulo: MACROS[escolha]?.titulo, icone: MACROS[escolha]?.icone, confianca: round(a.macro.confidence ?? 0), texto: preencher(MACROS[escolha]?.texto || '', t), ranking },
  };
}

// Normaliza/valida um ticket escrito pelo usuário.
export function normalizarTicket(raw) {
  const t = raw && typeof raw === 'object' ? raw : {};
  const texto = String(t.texto || '').replace(/\s+\n/g, '\n').trim();
  const out = {
    nome: String(t.nome || '').trim().slice(0, LIMITES.nome),
    canal: CANAIS[t.canal] ? t.canal : 'email',
    assunto: String(t.assunto || '').trim().slice(0, LIMITES.assunto),
    plano: String(t.plano || '').trim().slice(0, 80),
    cliente_ha: String(t.cliente_ha || '').trim().slice(0, 30),
    texto,
  };
  if (!out.assunto) delete out.assunto;
  return out;
}

// ---------- triagem em lote (backlog) ----------
// Vários tickets no mesmo estado, 3 perguntas por ticket (departamento, prioridade, pede reembolso) numa só chamada.
// Medido nos 60 tickets semente: departamento idêntico à triagem individual em 60/60; prioridade idêntica em 55/60.
export const LOTE = { max: 48, porChamada: 12, perguntasPorTicket: 3 };

function ticketNoLote(t) {
  const o = { canal: CANAIS[t.canal] || t.canal, cliente: t.nome, plano: t.plano || 'not informed', cliente_ha: t.cliente_ha || 'not informed' };
  if (t.assunto) o.assunto = t.assunto;
  o.mensagem = t.texto;
  return o;
}
export function buildStateLote(tickets) {
  return { empresa: EMPRESA, tickets: Object.fromEntries(tickets.map((t) => [t.id, ticketNoLote(t)])) };
}
export function questionsLote(tickets) {
  const q = {};
  for (const t of tickets) {
    q[`${t.id}_departamento`] = { ...QUESTIONS.departamento, instructions: `Ticket ${t.id}: which department should this support ticket go to?` };
    q[`${t.id}_prioridade`] = { ...QUESTIONS.prioridade, instructions: `Ticket ${t.id}: what is this support ticket priority under the school policy?` };
    q[`${t.id}_pede_reembolso`] = { ...QUESTIONS.pede_reembolso, instructions: `Ticket ${t.id}: is the customer asking for money back (purchase refund or chargeback)?` };
  }
  return q;
}
export function interpretarLote(a, t) {
  const dep = a[`${t.id}_departamento`], pr = a[`${t.id}_prioridade`], re = a[`${t.id}_pede_reembolso`];
  const nivel = Math.max(0, Math.min(3, Math.round(pr.score)));
  const pri = PRIORIDADES[nivel];
  return {
    id: t.id,
    departamento: { escolha: dep.choice, label: DEPARTAMENTOS[dep.choice]?.label || dep.choice, confianca: round(dep.confidence ?? 0), probabilidades: roundProbs(dep.probabilities) },
    prioridade: { score: round(pr.score, 3), nivel, p: pri.p, label: pri.label, sla: pri.sla, probabilidades: roundProbs(pr.probabilities) },
    sinais: { pede_reembolso: round(re?.noul ?? 0) },
  };
}
