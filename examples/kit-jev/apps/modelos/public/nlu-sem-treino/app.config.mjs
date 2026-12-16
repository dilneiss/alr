// NLU Without Training — customers write naturally, including slang, and Jev selects one of 12 Portuguese intents without training.
// To adapt: replace INTENCOES with YOUR bot's intents (one or two description sentences each) and update the panel responses.
const LIMIAR = 0.6; // below this confidence, the bot asks before acting instead of guessing

const INTENCOES = [
  { id: 'saldo_extrato', rotulo: 'Balance and statement', icone: '💰', desc: 'wants to check the account balance, view a statement, or see recent transactions', bot: 'Your balance and recent transactions are below. 👇' },
  { id: 'pix_enviar', rotulo: 'Send a Pix', icone: '💸', desc: 'wants to send money to someone using Pix or a bank transfer', bot: 'Let’s send a Pix! Who should receive it, and how much?' },
  { id: 'pix_chave', rotulo: 'Pix key', icone: '🔑', desc: 'wants to register, change, delete, or check their Pix key (tax ID, phone, email, or random key)', bot: 'Opening your Pix keys.' },
  { id: 'cartao_bloquear', rotulo: 'Block a card', icone: '🔒', desc: 'card was lost, stolen, misplaced, or possibly cloned; wants to block or freeze it', bot: 'I’ll block your card now. Confirm with your password. 🔒' },
  { id: 'cartao_limite', rotulo: 'Card limit', icone: '📈', desc: 'wants to check the credit card limit or request a higher limit', bot: 'Here is your limit. Would you like to request an increase?' },
  { id: 'fatura', rotulo: 'Card bill', icone: '🧾', desc: 'wants to view, pay, pay early, or split a credit card bill, or check its due date', bot: 'Opening your bill. You can pay it, pay early, or split it into installments.' },
  { id: 'pagar_conta', rotulo: 'Pay a bill', icone: '📄', desc: 'wants to pay a bank slip, utility bill, internet bill, or tax, or schedule a payment', bot: 'Point your camera at the barcode.' },
  { id: 'contestar_compra', rotulo: 'Unrecognized purchase', icone: '⚠️', desc: 'saw a purchase, charge, or debit they did not make or recognize and wants to dispute it or request a refund', bot: 'Let’s dispute it. Which purchase do you not recognize?' },
  { id: 'emprestimo', rotulo: 'Loan', icone: '🏦', desc: 'wants to estimate, request, or learn the terms of a personal loan or credit', bot: 'Opening the loan calculator.' },
  { id: 'investir', rotulo: 'Investments', icone: '📊', desc: 'wants to save, invest, withdraw money, or check returns (savings, CDB, or savings account)', bot: 'Your investments and their returns are here.' },
  { id: 'cadastro', rotulo: 'Update account details', icone: '🪪', desc: 'wants to change their address, phone, email, preferred name, or app password', bot: 'Opening your account details.' },
  { id: 'encerrar_conta', rotulo: 'Close the account', icone: '🚪', desc: 'wants to close, cancel, or terminate their bank account', bot: 'We’re sorry to hear that. Before you close it, may I ask what happened?' },
  { id: 'nao_entendi', rotulo: 'Not understood', icone: '🤷', desc: 'only greets, thanks, or chats without a request; asks for a service the bank does not offer; or writes too unclearly to determine what they want', bot: 'How can I help: balance, Pix, card, or bill?' },
];

const minuscula = (s) => s.charAt(0).toLowerCase() + s.slice(1); // "Send a Pix" → "send a Pix"
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'nlu-sem-treino',
  titulo: 'NLU Without Training',
  emoji: '🗨️',
  categoria: 'construtores',
  ordem: 59,
  resumo: 'Write your bot intents in plain words and you are done: Jev understands customers with slang and typos, without training anything.',
  descricao: 'Instead of hundreds of training phrases per intent, this digital bank uses short Portuguese descriptions for 12 intents. Jev picks one as the customer types. When confidence is low, the bot asks instead of guessing; fraud reports and angry customers go straight to a person.',
  marcas: ['instant', 'closed set', 'threshold'],
  motor: 'aovivo',
  tema: { acento: '#2aa7df', acento2: '#fbbf24' },
  origem: 'Independent measurement: a label-only router scored 66.7%; with two description sentences per option, it scored 97.5%.',

  contexto: {
    banco: 'Banco Tucano, a fictional digital bank for accounts, Pix, credit cards, loans, and investments in its app',
    canal: 'in-app chat; customers write as they speak, using slang, abbreviations, and typos',
  },

  aovivo: {
    skin: 'chat',
    campo: 'mensagem',
    janela: 'Banco Tucano chat · you are the customer',
    rotulo: 'Customer message',
    placeholder: 'Write as a customer would, e.g. “I lost my card, freeze it”…',
    dica: 'The intent can change as you type: Jev reevaluates after each pause.',
    digitar: true,
    velocidade: 1.1,
    pausa: 3600,
  },

  decisoes: [
    {
      id: 'intencao', tipo: 'choice', papel: 'destaque', titulo: 'Intent',
      pergunta: 'What is the main intent of the customer’s message in the bank chat? If the message does not request a bank service, or the customer’s intent is unclear, choose nao_entendi.',
      opcoes: INTENCOES.map((i) => ({ id: i.id, rotulo: i.rotulo, icone: i.icone, desc: i.desc })),
    },
    {
      id: 'precisa_humano', tipo: 'noul', papel: 'alerta', titulo: 'Human agent', rotulo: 'needs a person', icone: '🙋', limiar: 0.5,
      mensagem: 'Hand off to a human agent now', mensagemOk: 'The bot can handle this',
      pergunta: 'Should this message go to a human agent now? Yes if the customer asks for a person, is very upset or threatens to complain, or reports an active scam (someone asking for a code, password, or money). No for a routine request the app can handle.',
    },
  ],

  // Top panel: the bot response, selected by intent and confidence threshold.
  render(r) {
    const resp = (r && r.respostas) || {};
    const a = resp.intencao;
    if (!a) return '';
    const conf = (a.probabilities || {})[a.choice] || 0;
    const it = INTENCOES.find((x) => x.id === a.choice) || INTENCOES[INTENCOES.length - 1];
    const humano = resp.precisa_humano && resp.precisa_humano.noul >= 0.5;
    let fala = it.bot;
    let nota = a.choice === 'nao_entendi' ? 'No service request: the bot invites the customer to continue.' : `${Math.round(conf * 100)}% confidence: the bot acts on its own.`;
    if (conf < LIMIAR) {
      // When uncertain, ask about the two most likely intents (excluding "not understood").
      const duas = Object.entries(a.probabilities || {}).filter(([k]) => k !== 'nao_entendi').sort((x, y) => y[1] - x[1]).slice(0, 2)
        .map(([k]) => minuscula((INTENCOES.find((x) => x.id === k) || { rotulo: k }).rotulo));
      fala = `Just to make sure I understand: is this about ${duas.join(' or ')}?`;
      nota = `${Math.round(conf * 100)}% confidence, below ${Math.round(LIMIAR * 100)}%: the bot asks before acting.`;
    }
    if (humano) { fala = `I’ve asked someone on our team to speak with you. 🙋 ${it.id === 'nao_entendi' ? '' : '(topic: ' + minuscula(it.rotulo) + ')'}`; nota = 'Jev requested a human agent.'; }
    return `<div class="mj-widget mj-painel-box"><h4>Bot response <span class="tp">${esc(it.icone)} ${esc(it.rotulo)}</span></h4>`
      + `<div style="padding:11px 14px;border-radius:16px 16px 16px 4px;background:color-mix(in srgb, var(--mj-acento) 14%, var(--mj-card));border:1px solid color-mix(in srgb, var(--mj-acento) 35%, transparent);font-size:14.5px;line-height:1.45">🐦 ${esc(fala.trim())}</div>`
      + `<p class="dim" style="margin:8px 0 0;font-size:12.5px">${esc(nota)}</p></div>`;
  },

  exemplos: [
    { titulo: 'Lost card', texto: 'mano perdi meu cartão no rolê ontem, trava ele aí pfv', esperado: { intencao: 'cartao_bloquear', precisa_humano: false } },
    { titulo: 'High bill', texto: 'a fatura veio salgada demais, rola parcelar?', esperado: { intencao: 'fatura', precisa_humano: false } },
    // Intentionally ambiguous: there is no "Pix not received" intent, so confidence drops and the bot asks.
    { titulo: 'Pix did not arrive', texto: 'o pix q eu mandei ontem n caiu ainda', esperado: { precisa_humano: false } },
    { titulo: 'Suspicious purchase', texto: 'brotou uma compra de 1.200 conto q eu nunca fiz!! to pistola, quero falar com gente de verdade', esperado: { intencao: 'contestar_compra', precisa_humano: true } },
    { titulo: 'Just saying hi', texto: 'eae blz? só passando msm kkk', esperado: { intencao: 'nao_entendi', precisa_humano: false } },
  ],
};
