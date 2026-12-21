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
const LEGACY_TYPE_KEYS = {
  falso_parente: 'fake_relative', falso_banco: 'fake_bank', taxa_entrega: 'fake_delivery_fee',
  emprego_falso: 'fake_job', investimento_milagroso: 'miracle_investment', roubo_de_conta: 'account_theft',
  premio_falso: 'fake_prize', boleto_falso: 'fake_invoice', romance: 'romance_scam',
  sequestro_falso: 'fake_kidnapping', outro_golpe: 'other_scam', nao_e_golpe: 'not_a_scam',
};
let stats = { analyses: 0, scams: 0, byType: {} };
try {
  const raw = JSON.parse(fs.readFileSync(STATS, 'utf8'));
  const legacyByType = raw.byType || raw.porTipo || {};
  stats = {
    analyses: Number(raw.analyses ?? raw.analises ?? 0),
    scams: Number(raw.scams ?? raw.golpes ?? 0),
    byType: Object.fromEntries(Object.entries(legacyByType).map(([k, v]) => [LEGACY_TYPE_KEYS[k] || k, v])),
  };
} catch {}
const saveStats = () => fs.writeFile(STATS, JSON.stringify(stats), () => {});

const TYPES = {
  fake_relative: 'Fake relative/friend: claims to have a new number and asks for money or an urgent favor',
  fake_bank: 'Fake bank/card center: purchase alert, block or asking you to call/confirm details',
  fake_delivery_fee: 'Fake delivery/post office/customs fee: parcel held until a fee is paid',
  fake_job: 'Fake job or "paid tasks": earn money liking videos, reviewing products, etc.',
  miracle_investment: 'Miracle investment: guaranteed profit, trading bot, pyramid scheme, crypto',
  account_theft: 'Account theft: asks for a verification code/SMS, password or WhatsApp/app access',
  fake_prize: 'Fake prize/raffle: "you won", but you must pay a fee to release it',
  fake_invoice: 'Fake invoice or charge: debt, settlement, credit bureau, bill with an urgent discount',
  romance_scam: 'Romance/virtual friendship scam: an online relationship that ends in a request for money',
  fake_kidnapping: 'Fake kidnapping or emergency: a threat against a relative demanding payment',
  other_scam: 'Another type of scam or fraud',
  not_a_scam: 'Not a scam: a legitimate message, personal or commercial, with no intent to deceive',
};
const TYPE_LABEL = {
  fake_relative: 'Fake relative / "I changed my number"', fake_bank: 'Fake bank center', fake_delivery_fee: 'Fake delivery fee',
  fake_job: 'Fake job / paid tasks', miracle_investment: 'Miracle investment', account_theft: 'Account theft (code/password)',
  fake_prize: 'Fake prize', fake_invoice: 'Fake invoice / charge', romance_scam: 'Romance scam', fake_kidnapping: 'Fake kidnapping',
  other_scam: 'Other scam', not_a_scam: 'Not a scam',
};
const SIGNALS = [
  ['signal_urgency', 'urgency', 'Time pressure / urgency', 'Does the message create urgency or time pressure (e.g. "today", "within 24h", "immediately", "last spots")?'],
  ['signal_money', 'money_request', 'Asks for money, PIX or a fee', 'Does the message ask for money, a bank transfer, a deposit, a fee payment or an invoice payment?'],
  ['signal_data', 'data_request', 'Asks for a code, password or data', 'Does the message ask for a verification code, password, token, card details, national ID or other personal data?'],
  ['signal_link', 'suspicious_link', 'Suspicious link or site', 'Does the message contain a link or ask you to open a site that does not look like the official site of the company mentioned?'],
  ['signal_impersonation', 'impersonation', 'Uses a known name', 'Does the message claim to come from a bank, company, public agency, brand, or a relative/friend with a new number, and use that identity to ask for something or raise an alert?'],
  ['signal_too_good', 'too_good', 'Too good to be true', 'Does the message promise a gain, prize, profit, easy job or a discount that is too good to be true?'],
  ['signal_number_change', 'number_change', 'Number or channel change', 'Does the message say the person changed number/account or try to move the conversation to another channel?'],
  ['signal_threat', 'threat', 'Threat or fear', 'Does the message use a threat or fear (block, deactivation, lawsuit, arrest, damaged credit, danger to a relative)?'],
];
const ACTIONS = {
  do_not_reply_block: 'Do not reply, block the contact and report the message',
  confirm_other_channel: 'Call the person on the old number (or by video) before any payment',
  official_bank_only: 'Talk to the bank only through the official app or the number on the back of the card',
  do_not_click_link: 'Do not click the link; reach the official site by typing the address yourself',
  never_share_code: 'Never share verification codes or passwords; turn on two-step verification',
  distrust_promise: 'Be suspicious: guaranteed profit and prizes that charge a fee do not exist',
  safe_to_reply: 'Looks safe: you can reply normally, with the usual care',
};
const ACTION_LABEL = {
  do_not_reply_block: 'Do not reply. Block and report.', confirm_other_channel: 'Confirm through another channel before paying.',
  official_bank_only: 'Talk to the bank only through official channels.', do_not_click_link: 'Do not click the link.',
  never_share_code: 'Never share codes or passwords.', distrust_promise: 'Too-good promise = scam.', safe_to_reply: 'Looks safe.',
};
const ACTION_DETAIL = {
  do_not_reply_block: 'Scammers test who replies. Do not interact, block the number and use "Report" in WhatsApp. If you already paid, tell your bank right away and file a police report.',
  confirm_other_channel: 'Call the person on their old number or start a video call. Ask something only they would know. A real relative will understand the delay.',
  official_bank_only: 'Banks do not ask for passwords, codes or transfers by message. Open the bank app or call the number printed on the back of your card — never the number in the message.',
  do_not_click_link: 'Scam links imitate official sites with similar addresses. Type the official address in the browser or use the company app.',
  never_share_code: 'The 6-digit code is the key to your account. Whoever asks for it is trying to steal it. Turn on two-step verification under Settings → Account.',
  distrust_promise: 'Nobody guarantees profit and no real prize charges a release fee. Search the company name + "scam" before any payment.',
  safe_to_reply: 'We found no signs of a scam. Even so: never send codes, passwords or money without confirming who is on the other side.',
};

const EXAMPLES = [
  { label: '👩 "Mom, I changed my number"', text: 'Hi mom, I changed my number, this is my new one, save it. I need an urgent favor, can you send me $1,850 right now? I will pay you back tomorrow morning, my banking app froze' },
  { label: '🏦 Bank center', text: 'BANK ALERT: We detected a $2,349.90 purchase on your card ending 8812. If you do not recognize it, call 0800 591 2210 immediately or reply CANCEL to block.' },
  { label: '📦 Postal fee', text: 'POST OFFICE: your parcel BR882931774 is held for non-payment of the $36.90 customs fee. Settle it within 24h to avoid the return: https://post-tracking.parcel-br.com/pay' },
  { label: '💼 Easy job', text: 'Hello! We are the Digital Media agency and we are hiring for remote work: earn $300 to $800 a day just liking videos on YouTube. No experience needed. Message us on WhatsApp to start today!' },
  { label: '📈 Trading bot', text: 'Invest $500 today and receive $5,000 in 7 days with our AI trading bot. GUARANTEED profit. Last 3 spots in the class, message me privately!' },
  { label: '🔐 WhatsApp code', text: 'WhatsApp Support: your account will be deactivated in 24 hours for violating the terms of use. To keep your account active, enter the 6-digit code we sent by SMS.' },
  { label: '🎁 Prize with fee', text: 'CONGRATULATIONS!!! Your ID was drawn in the Prize Receipt program. To release the $8,700.00 prize just pay the $97.00 release fee via bank transfer to the key below.' },
  { label: '📄 Credit cleanup', text: 'Credit Bureau Clean Name: your $4,380.00 debt can be settled for only $199.00 TODAY ONLY. Pay the invoice at the link to clear your name: bureau-settlement.online/invoice' },
  { label: '🍽️ Saturday lunch', text: 'Hi, how are you? Just confirming our Saturday lunch at 1 pm at that corner restaurant. Bring Ju too! Kisses' },
  { label: '💳 Purchase approved', text: 'Nubank: Purchase approved for $42.90 at SAO JORGE BAKERY on card ending 4421. If you do not recognize it, open the Nubank app.' },
  { label: '🩺 Appointment booked', text: 'Hello, Marina! Your appointment with Dr. Paula Andrade is confirmed for 10/12 at 3 pm. To reschedule, just reply to this message. Good Life Clinic.' },
];

function buildQuestions() {
  const q = {
    is_scam: { type: 'noul', instructions: 'Is this message an attempt at a scam, fraud or phishing against the person who received it?', criteria: { true: 'It is a scam: tries to trick the victim into giving money, data, codes or access', false: 'Legitimate or harmless message, with no intent to deceive' } },
    scam_type: { type: 'choice', instructions: 'Which type of scam does this message represent? If it is not a scam, choose not_a_scam.', criteria: TYPES },
    severity: { type: 'score', instructions: 'What is the potential loss if the person does what the message asks?', criteria: [
      'None: harmless everyday message',
      'Low: advertising, spam or annoyance, with no real risk',
      'Medium: may expose personal data or lead to a suspicious site',
      'High: may cause loss of money or of the account',
      'Critical: asks for an immediate payment or access codes, under pressure',
    ] },
    action: { type: 'choice', instructions: 'What is the most useful guidance for whoever received this message?', criteria: ACTIONS },
  };
  for (const [id, , , instr] of SIGNALS) q[id] = { type: 'noul', instructions: instr };
  return q;
}

const QUESTIONS = buildQuestions();

const app = createApp({ name: 'golpe', publicDir: new URL('./public/', import.meta.url) });

app.get('/api/examples', () => ({ ok: true, examples: EXAMPLES, types: TYPE_LABEL }));
app.get('/api/stats', () => ({ ok: true, analyses: stats.analyses, scams: stats.scams, by_type: stats.byType }));

app.post('/api/analyze', async ({ body, jev }) => {
  const text = String(body.text || '').trim();
  if (text.length < 8) throw new HttpError(400, 'Paste a message with at least a few words.');
  if (text.length > 4000) throw new HttpError(400, 'Message too long (4,000 characters maximum).');
  const r = await jev({ state: { message_received: text, context: 'Message received by WhatsApp, SMS or email.' }, questions: QUESTIONS, cache: !!body.example });
  const a = r.answers;
  const p = a.is_scam.noul;
  const topType = top(a.scam_type.probabilities);
  const verdict = p >= 0.7 ? 'scam' : p >= 0.35 ? 'suspicious' : 'safe';
  const signals = SIGNALS.map(([id, outId, label]) => ({ id: outId, label, p: a[id]?.noul ?? 0 })).sort((x, y) => y.p - x.p);
  if (!body.partial) {
    stats.analyses++; if (verdict === 'scam') { stats.scams++; stats.byType[a.scam_type.choice] = (stats.byType[a.scam_type.choice] || 0) + 1; }
    saveStats();
  }
  return {
    ok: true,
    verdict, scam_probability: p,
    type: { choice: a.scam_type.choice, label: TYPE_LABEL[a.scam_type.choice], confidence: a.scam_type.confidence, probabilities: a.scam_type.probabilities, ranking: topType.slice(0, 5).map(([k, v]) => ({ id: k, label: TYPE_LABEL[k], p: v })) },
    severity: a.severity,
    signals,
    action: { choice: a.action.choice, title: ACTION_LABEL[a.action.choice], detail: ACTION_DETAIL[a.action.choice], probabilities: a.action.probabilities },
    latency_ms: r.latency_ms, cost: r.cost, n_questions: Object.keys(QUESTIONS).length, cached: r.cached,
    _jev: r.debug,
  };
}, { rate: 50 });

app.start(+(process.env.PORT || 4112));
