// Reply-Aware Payment Follow-Up — reads a customer's response to a payment reminder and prepares the next message.
// To adapt: change the company, reminder, response categories, message templates, and sample replies.
const LIMIAR = 0.7; // Below this confidence, a human agent reviews the reply.
const AGRESSIVO = 0.6; // At or above this confidence, pause automation and hand off to a senior agent.
const MODELOS = {
  promessa: (n) => `Sounds good, ${n}! 🙌 We’ve made a note. If helpful, our Pix address is cobranca@fibraserra.com.br.`,
  ja_pagou: (n) => `Thank you, ${n}! Could you send the receipt here? We’ll stop the reminder once we confirm the payment.`,
  dificuldade: (n) => `${n}, thanks for letting us know. We can split the payment into up to three interest-free installments. Would you like a proposal?`,
  contestacao: (n) => `I understand, ${n}. We’ve paused the reminder, and our finance team will review your bill within one business day.`,
  numero_errado: () => 'Sorry about that! We’ll remove this number from our list right away.',
  outro: (n) => `${n}, a team member will continue this conversation here.`,
};
const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const brl = (v) => new Intl.NumberFormat('pt-BR', { style: 'currency', currency: 'BRL' }).format(v || 0);
const caixa = (cor, html) => `<span style="display:block;margin-top:4px;padding:6px 8px;border-radius:8px;border-left:3px solid ${cor};background:color-mix(in srgb, ${cor} 10%, transparent);font-size:12px;line-height:1.35;white-space:normal">${html}</span>`;

export default {
  id: 'regua-cobranca',
  titulo: 'Dunning That Understands Replies',
  emoji: '💸',
  categoria: 'atendimento',
  ordem: 15,
  resumo: 'It reads every reply to a payment reminder ("paying Friday", "already paid", "that amount is wrong") and gets the next message ready.',
  descricao: 'The follow-up sends a payment reminder, then Jev classifies each reply: payment promise, already paid, financial difficulty, dispute, wrong number, or other, and checks for aggression. The code selects a prepared response; aggressive replies pause automation, and low-confidence replies go to a human agent.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#0891b2', acento2: '#34d399' },

  contexto: {
    empresa: 'Fibra Serra — internet provider in Caxias do Sul, Brazil, with 4,000 customers',
    lembrete_enviado: 'Hi, {nome}! This is Fibra Serra. Your October bill was due on the 10th. If you have already paid, please disregard this message. Can I help with anything?',
    hoje: 'October 20, 2026',
  },

  decisoes: [
    {
      id: 'tipo', tipo: 'choice', titulo: 'Reply type',
      pergunta: 'The customer received an overdue-bill reminder (context.lembrete_enviado) and replied. What kind of reply is it? Says when they will pay or asks for a bill or Pix details → payment promise. Says they already paid → already paid. Wants to pay but cannot now, or asks for installments, a discount, or more time → financial difficulty. Disputes the charge (wrong amount, poor service, already canceled) → dispute. Not the customer → wrong number. Anything else → other.',
      opcoes: [
        { id: 'promessa', rotulo: 'Payment promise', icone: '🤝', cor: '#22c55e', desc: 'says when they will pay or asks for a bill or Pix details' },
        { id: 'ja_pagou', rotulo: 'Already paid', icone: '✅', cor: '#60a5fa', desc: 'says they already paid, sent a receipt, or use automatic debit' },
        { id: 'dificuldade', rotulo: 'Financial difficulty', icone: '🆘', cor: '#f59e0b', desc: 'wants to pay but cannot right now; asks for installments, a discount, or more time' },
        { id: 'contestacao', rotulo: 'Dispute', icone: '⚖️', cor: '#f87171', desc: 'disputes the charge because of an incorrect amount, service issue, or prior cancellation' },
        { id: 'numero_errado', rotulo: 'Wrong number', icone: '📵', cor: '#94a3b8', desc: 'the person is not the customer or the number is incorrect' },
        { id: 'outro', rotulo: 'Other', icone: '💬', cor: '#a78bfa', desc: 'any other reply, such as “ok,” asking for an agent, or saying someone else pays the bill' },
      ],
    },
    {
      id: 'agressivo', tipo: 'noul', titulo: 'Aggressive reply', rotulo: 'aggressive', icone: '🧯', tom: 'ruim', alerta: true, limiar: AGRESSIVO,
      pergunta: 'Is the reply aggressive, with insults, threats, or clear anger (all-caps shouting, “thieves,” “this is ridiculous”)?',
    },
  ],

  fluxo: {
    colunas: 'tipo',
    rotuloItem: 'Customer reply',
    rotuloFila: 'Reminder replies',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: LIMIAR, rotulo: 'Agent review', icone: '🎧' },
    cartao: { titulo: 'nome', texto: 'resposta', meta: 'hora', valor: 'valor', avatar: 'avatar' },
    entrada: { placeholder: 'Paste a customer reply to the payment reminder…', botao: 'Read reply' },
    rotuloFeitos: 'replies',
  },
  textoItem: (r) => `Customer: ${r.nome} · bill of ${brl(r.valor)} overdue since Oct 10\nReply to the reminder: “${r.resposta}”`,

  // The company sends the prepared lane template; Jev only chooses the reply category.
  cartaoExtra(item, resp) {
    const a = resp.tipo;
    if (!a) return '';
    const conf = Math.max(...Object.values(a.probabilities || { x: 0 }));
    const nome = String(item.nome || 'tudo bem').split(' ')[0];
    if (resp.agressivo && resp.agressivo.noul >= AGRESSIVO) return caixa('#f87171', '🧯 <b>Automation paused:</b> a senior agent will reply; no automatic message will be sent.');
    if (conf < LIMIAR) return caixa('#94a3b8', '🎧 <b>Agent review</b> is required before sending anything.');
    const m = MODELOS[a.choice];
    return m ? caixa('var(--mj-acento)', `✉️ <b>Next message:</b> ${esc(m(nome))}`) : '';
  },
  aoDecidir(item, resp, extra) {
    if (resp.tipo && resp.tipo.choice === 'promessa') extra.promessas = (extra.promessas || 0) + 1;
    if (resp.agressivo && resp.agressivo.noul >= AGRESSIVO) extra.pausadas = (extra.pausadas || 0) + 1;
  },
  resumoExtra(extra) {
    return [
      { rotulo: 'payment promises', valor: String(extra.promessas || 0) },
      { rotulo: 'automation pauses (aggressive replies)', valor: String(extra.pausadas || 0) },
    ];
  },

  dados: [
    { id: 'r1', nome: 'Lúcia Ferreira', avatar: '👩', hora: '09:02', valor: 109.9, resposta: 'Pago na sexta sem falta, recebo dia 23 😊', esperado: { tipo: 'promessa', agressivo: false } },
    { id: 'r2', nome: 'Marcos Paulo', avatar: '🧔', hora: '09:05', valor: 109.9, resposta: 'Já paguei ontem pelo Pix, vou mandar o comprovante aqui', esperado: { tipo: 'ja_pagou', agressivo: false } },
    { id: 'r3', nome: 'Sandra Melo', avatar: '👩‍🦳', hora: '09:11', valor: 189.9, resposta: 'Essa fatura veio R$ 189,90 e o meu plano é de R$ 109,90. Não vou pagar isso não', esperado: { tipo: 'contestacao', agressivo: false } },
    { id: 'r4', nome: 'Jefferson Alves', avatar: '🧑', hora: '09:14', valor: 109.9, resposta: 'Fui demitido mês passado, tô sem condição agora. Dá pra parcelar?', esperado: { tipo: 'dificuldade', agressivo: false } },
    { id: 'r5', nome: 'Rogério Lima', avatar: '❔', hora: '09:20', valor: 109.9, resposta: 'Quem é? Não conheço nenhum Rogério', esperado: { tipo: 'numero_errado' } },
    { id: 'r6', nome: 'Cláudio Souza', avatar: '😡', hora: '09:26', valor: 109.9, resposta: 'Vocês são uns LADRÕES, a internet caiu a semana inteira e ainda querem cobrar? Vou no Procon amanhã', esperado: { tipo: 'contestacao', agressivo: true } },
    { id: 'r7', nome: 'Tatiane Rocha', avatar: '🙂', hora: '09:31', valor: 109.9, resposta: 'ok', esperado: { tipo: 'outro', agressivo: false } },
    { id: 'r8', nome: 'Vânia Couto', avatar: '👩‍🦱', hora: '09:38', valor: 109.9, resposta: 'Consigo pagar metade agora e metade dia 5, pode ser?', esperado: { tipo: 'dificuldade' } },
    { id: 'r21', nome: 'Ivone Carvalho', avatar: '🤨', hora: '09:41', valor: 109.9, resposta: 'Tá, mas vai ter juros? Se tiver multa eu não pago' },
    { id: 'r9', nome: 'Bruno Teixeira', avatar: '🧑‍🦱', hora: '09:44', valor: 109.9, resposta: 'manda o boleto atualizado que eu pago hj', esperado: { tipo: 'promessa' } },
    { id: 'r10', nome: 'Regina Alves', avatar: '👵', hora: '09:51', valor: 109.9, resposta: 'Cancelei o serviço em setembro, tenho até o protocolo 2025-88123. Não devo nada', esperado: { tipo: 'contestacao' } },
    { id: 'r11', nome: 'Pedro Henrique', avatar: '🧳', hora: '10:02', valor: 109.9, resposta: 'Tô viajando, volto dia 2 e resolvo', esperado: { tipo: 'promessa' } },
    { id: 'r12', nome: 'Simone Ribeiro', avatar: '👩‍💼', hora: '10:07', valor: 109.9, resposta: 'Quero falar com um atendente de verdade', esperado: { tipo: 'outro' } },
    { id: 'r13', nome: 'Fábio Nunes', avatar: '😤', hora: '10:15', valor: 109.9, resposta: 'Para de me mandar mensagem, que saco!!! Já falei que pago dia 15', esperado: { tipo: 'promessa', agressivo: true } },
    { id: 'r14', nome: 'Kátia Lemos', avatar: '📎', hora: '10:22', valor: 109.9, resposta: 'Mandei o comprovante ontem pro e-mail do financeiro, vocês não leem?', esperado: { tipo: 'ja_pagou' } },
    { id: 'r15', nome: 'Juliano Prates', avatar: '🙅', hora: '10:30', valor: 109.9, resposta: 'Não sou cliente de vocês, devem ter cadastrado errado. Me tirem dessa lista', esperado: { tipo: 'numero_errado' } },
    { id: 'r16', nome: 'Renata Dias', avatar: '🙃', hora: '10:41', valor: 109.9, resposta: 'Hahaha boa piada, internet que não funciona e conta que chega certinho', esperado: { tipo: ['contestacao', 'outro'] } },
    { id: 'r22', nome: 'Otávio Reis', avatar: '🤷', hora: '10:44', valor: 109.9, resposta: 'pago quando der' },
    { id: 'r17', nome: 'Mauro Lopes', avatar: '👨', hora: '10:48', valor: 109.9, resposta: 'Recebi sim, obrigado pelo lembrete! Pago amanhã cedo', esperado: { tipo: 'promessa', agressivo: false } },
    { id: 'r18', nome: 'Doralice Santos', avatar: '👩‍🦰', hora: '10:55', valor: 109.9, resposta: 'Meu marido que paga essas contas, vou repassar pra ele', esperado: { tipo: 'outro' } },
    { id: 'r19', nome: 'Giovana Prado', avatar: '😔', hora: '11:03', valor: 109.9, resposta: 'Tô desempregada e com dois filhos, não tenho como pagar esse mês', esperado: { tipo: 'dificuldade', agressivo: false } },
    { id: 'r20', nome: 'Edson Pereira', avatar: '🏦', hora: '11:10', valor: 109.9, resposta: 'Tá no débito automático, deve ter saído hoje', esperado: { tipo: 'ja_pagou' } },
  ],
};
