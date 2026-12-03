// Scam Detector — paste any message (WhatsApp, SMS, email) and Jev tells you, in ~300 ms,
// whether it is a scam, which type, which warning signs show up and what to do. A single call, 12 questions.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createApp, HttpError, top } from '../../shared/server/kit.mjs';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const DATA_DIR = process.env.DATA_DIR || path.join(DIR, 'data-runtime'); // generated at runtime (outside the deploy)
fs.mkdirSync(DATA_DIR, { recursive: true });
const STATS = path.join(DATA_DIR, 'stats.json');
let stats = { analises: 0, golpes: 0, porTipo: {} };
try { stats = { ...stats, ...JSON.parse(fs.readFileSync(STATS, 'utf8')) }; } catch {}
const saveStats = () => fs.writeFile(STATS, JSON.stringify(stats), () => {});

const TIPOS = {
  falso_parente: 'Fake relative/friend: claims to have a new number and asks for money or an urgent favor',
  falso_banco: 'Fake bank/card center: purchase alert, block or asking you to call/confirm details',
  taxa_entrega: 'Fake delivery/post office/customs fee: parcel held until a fee is paid',
  emprego_falso: 'Fake job or "paid tasks": earn money liking videos, reviewing products, etc.',
  investimento_milagroso: 'Miracle investment: guaranteed profit, trading bot, pyramid scheme, crypto',
  roubo_de_conta: 'Account theft: asks for a verification code/SMS, password or WhatsApp/app access',
  premio_falso: 'Fake prize/raffle: "you won", but you must pay a fee to release it',
  boleto_falso: 'Fake invoice or charge: debt, settlement, credit bureau, bill with an urgent discount',
  romance: 'Romance/virtual friendship scam: an online relationship that ends in a request for money',
  sequestro_falso: 'Fake kidnapping or emergency: a threat against a relative demanding payment',
  outro_golpe: 'Another type of scam or fraud',
  nao_e_golpe: 'Not a scam: a legitimate message, personal or commercial, with no intent to deceive',
};
const TIPO_LABEL = {
  falso_parente: 'Fake relative / "I changed my number"', falso_banco: 'Fake bank center', taxa_entrega: 'Fake delivery fee',
  emprego_falso: 'Fake job / paid tasks', investimento_milagroso: 'Miracle investment', roubo_de_conta: 'Account theft (code/password)',
  premio_falso: 'Fake prize', boleto_falso: 'Fake invoice / charge', romance: 'Romance scam', sequestro_falso: 'Fake kidnapping',
  outro_golpe: 'Other scam', nao_e_golpe: 'Not a scam',
};
const SINAIS = [
  ['sinal_urgencia', 'Time pressure / urgency', 'Does the message create urgency or time pressure (e.g. "today", "within 24h", "immediately", "last spots")?'],
  ['sinal_dinheiro', 'Asks for money, PIX or a fee', 'Does the message ask for money, a bank transfer, a deposit, a fee payment or an invoice payment?'],
  ['sinal_dados', 'Asks for a code, password or data', 'Does the message ask for a verification code, password, token, card details, national ID or other personal data?'],
  ['sinal_link', 'Suspicious link or site', 'Does the message contain a link or ask you to open a site that does not look like the official site of the company mentioned?'],
  ['sinal_imitacao', 'Uses a known name', 'Does the message claim to come from a bank, company, public agency, brand, or a relative/friend with a new number, and use that identity to ask for something or raise an alert?'],
  ['sinal_bom_demais', 'Too good to be true', 'Does the message promise a gain, prize, profit, easy job or a discount that is too good to be true?'],
  ['sinal_novo_numero', 'Number or channel change', 'Does the message say the person changed number/account or try to move the conversation to another channel?'],
  ['sinal_ameaca', 'Threat or fear', 'Does the message use a threat or fear (block, deactivation, lawsuit, arrest, damaged credit, danger to a relative)?'],
];
const ACOES = {
  nao_responder_bloquear: 'Do not reply, block the contact and report the message',
  confirmar_por_outro_canal: 'Call the person on the old number (or by video) before any payment',
  contatar_banco_oficial: 'Talk to the bank only through the official app or the number on the back of the card',
  nao_clicar_link: 'Do not click the link; reach the official site by typing the address yourself',
  nunca_passar_codigo: 'Never share verification codes or passwords; turn on two-step verification',
  desconfiar_promessa: 'Be suspicious: guaranteed profit and prizes that charge a fee do not exist',
  pode_responder: 'Looks safe: you can reply normally, with the usual care',
};
const ACAO_LABEL = {
  nao_responder_bloquear: 'Do not reply. Block and report.', confirmar_por_outro_canal: 'Confirm through another channel before paying.',
  contatar_banco_oficial: 'Talk to the bank only through official channels.', nao_clicar_link: 'Do not click the link.',
  nunca_passar_codigo: 'Never share codes or passwords.', desconfiar_promessa: 'Too-good promise = scam.', pode_responder: 'Looks safe.',
};
const ACAO_DETALHE = {
  nao_responder_bloquear: 'Scammers test who replies. Do not interact, block the number and use "Report" in WhatsApp. If you already paid, tell your bank right away and file a police report.',
  confirmar_por_outro_canal: 'Call the person on their old number or start a video call. Ask something only they would know. A real relative will understand the delay.',
  contatar_banco_oficial: 'Banks do not ask for passwords, codes or transfers by message. Open the bank app or call the number printed on the back of your card — never the number in the message.',
  nao_clicar_link: 'Scam links imitate official sites with similar addresses. Type the official address in the browser or use the company app.',
  nunca_passar_codigo: 'The 6-digit code is the key to your account. Whoever asks for it is trying to steal it. Turn on two-step verification under Settings → Account.',
  desconfiar_promessa: 'Nobody guarantees profit and no real prize charges a release fee. Search the company name + "scam" before any payment.',
  pode_responder: 'We found no signs of a scam. Even so: never send codes, passwords or money without confirming who is on the other side.',
};

const EXEMPLOS = [
  { rotulo: '👩 "Mom, I changed my number"', texto: 'Hi mom, I changed my number, this is my new one, save it. I need an urgent favor, can you send me $1,850 right now? I will pay you back tomorrow morning, my banking app froze' },
  { rotulo: '🏦 Bank center', texto: 'BANK ALERT: We detected a $2,349.90 purchase on your card ending 8812. If you do not recognize it, call 0800 591 2210 immediately or reply CANCEL to block.' },
  { rotulo: '📦 Postal fee', texto: 'POST OFFICE: your parcel BR882931774 is held for non-payment of the $36.90 customs fee. Settle it within 24h to avoid the return: https://post-tracking.parcel-br.com/pay' },
  { rotulo: '💼 Easy job', texto: 'Hello! We are the Digital Media agency and we are hiring for remote work: earn $300 to $800 a day just liking videos on YouTube. No experience needed. Message us on WhatsApp to start today!' },
  { rotulo: '📈 Trading bot', texto: 'Invest $500 today and receive $5,000 in 7 days with our AI trading bot. GUARANTEED profit. Last 3 spots in the class, message me privately!' },
  { rotulo: '🔐 WhatsApp code', texto: 'WhatsApp Support: your account will be deactivated in 24 hours for violating the terms of use. To keep your account active, enter the 6-digit code we sent by SMS.' },
  { rotulo: '🎁 Prize with fee', texto: 'CONGRATULATIONS!!! Your ID was drawn in the Prize Receipt program. To release the $8,700.00 prize just pay the $97.00 release fee via bank transfer to the key below.' },
  { rotulo: '📄 Credit cleanup', texto: 'Credit Bureau Clean Name: your $4,380.00 debt can be settled for only $199.00 TODAY ONLY. Pay the invoice at the link to clear your name: bureau-settlement.online/invoice' },
  { rotulo: '🍽️ Saturday lunch', texto: 'Hi, how are you? Just confirming our Saturday lunch at 1 pm at that corner restaurant. Bring Ju too! Kisses' },
  { rotulo: '💳 Purchase approved', texto: 'Nubank: Purchase approved for $42.90 at SAO JORGE BAKERY on card ending 4421. If you do not recognize it, open the Nubank app.' },
  { rotulo: '🩺 Appointment booked', texto: 'Hello, Marina! Your appointment with Dr. Paula Andrade is confirmed for 10/12 at 3 pm. To reschedule, just reply to this message. Bem Viver Clinic.' },
];

function buildQuestions() {
  const q = {
    e_golpe: { type: 'noul', instructions: 'Is this message an attempt at a scam, fraud or phishing against the person who received it?', criteria: { true: 'It is a scam: tries to trick the victim into giving money, data, codes or access', false: 'Legitimate or harmless message, with no intent to deceive' } },
    tipo: { type: 'choice', instructions: 'Which type of scam does this message represent? If it is not a scam, choose nao_e_golpe.', criteria: TIPOS },
    gravidade: { type: 'score', instructions: 'What is the potential loss if the person does what the message asks?', criteria: [
      'None: harmless everyday message',
      'Low: advertising, spam or annoyance, with no real risk',
      'Medium: may expose personal data or lead to a suspicious site',
      'High: may cause loss of money or of the account',
      'Critical: asks for an immediate payment or access codes, under pressure',
    ] },
    acao: { type: 'choice', instructions: 'What is the most useful guidance for whoever received this message?', criteria: ACOES },
  };
  for (const [id, , instr] of SINAIS) q[id] = { type: 'noul', instructions: instr };
  return q;
}
const QUESTIONS = buildQuestions();

const app = createApp({ name: 'golpe', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/exemplos', () => ({ ok: true, exemplos: EXEMPLOS, tipos: TIPO_LABEL }));
app.get('/api/stats', () => ({ ok: true, ...stats }));

app.post('/api/analisar', async ({ body, jev }) => {
  const texto = String(body.texto || '').trim();
  if (texto.length < 8) throw new HttpError(400, 'Paste a message with at least a few words.');
  if (texto.length > 4000) throw new HttpError(400, 'Message too long (4,000 characters maximum).');
  const r = await jev({ state: { mensagem_recebida: texto, contexto: 'Message received by WhatsApp, SMS or email.' }, questions: QUESTIONS, cache: !!body.exemplo });
  const a = r.answers;
  const p = a.e_golpe.noul;
  const tipoTop = top(a.tipo.probabilities);
  const veredito = p >= 0.7 ? 'golpe' : p >= 0.35 ? 'suspeito' : 'seguro';
  const sinais = SINAIS.map(([id, label]) => ({ id, label, p: a[id]?.noul ?? 0 })).sort((x, y) => y.p - x.p);
  if (!body.parcial) {
    stats.analises++; if (veredito === 'golpe') { stats.golpes++; stats.porTipo[a.tipo.choice] = (stats.porTipo[a.tipo.choice] || 0) + 1; }
    saveStats();
  }
  return {
    ok: true,
    veredito, prob_golpe: p,
    tipo: { escolha: a.tipo.choice, label: TIPO_LABEL[a.tipo.choice], confianca: a.tipo.confidence, probabilidades: a.tipo.probabilities, ranking: tipoTop.slice(0, 5).map(([k, v]) => ({ id: k, label: TIPO_LABEL[k], p: v })) },
    gravidade: a.gravidade,
    sinais,
    acao: { escolha: a.acao.choice, titulo: ACAO_LABEL[a.acao.choice], detalhe: ACAO_DETALHE[a.acao.choice], probabilidades: a.acao.probabilities },
    latency_ms: r.latency_ms, cost: r.cost, n_perguntas: Object.keys(QUESTIONS).length, cached: r.cached,
    _jev: r.debug,
  };
}, { rate: 50 });

app.start(+(process.env.PORT || 4112));
