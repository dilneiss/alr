// Command Bar That Understands — a Ctrl+K that accepts any sentence and picks one of the real actions in the billing system.
// To adapt: replace the actions (options in the "acao" decision) with those in your app, and update the sample data (CLIENTES, FATURAS, RECEBIDO).

const CLIENTES = [
  { nome: 'João Pedro Alves', chaves: ['joao'] },
  { nome: 'Clínica Bem-Estar', chaves: ['bem-estar', 'bem estar', 'clinica'] },
  { nome: 'Mercadinho Sol', chaves: ['mercadinho'] },
  { nome: 'Padaria Trigo Bom', chaves: ['padaria', 'trigo bom'] },
  { nome: 'Studio Pilates Ana Lima', chaves: ['pilates', 'ana lima'] },
];
const FATURAS = [
  { n: 1038, cliente: 'João Pedro Alves', valor: 3900, mes: 'setembro', status: 'paga' },
  { n: 1041, cliente: 'Padaria Trigo Bom', valor: 1200, mes: 'outubro', status: 'vencida' },
  { n: 1042, cliente: 'Clínica Bem-Estar', valor: 2850, mes: 'outubro', status: 'vencida' },
  { n: 1043, cliente: 'Mercadinho Sol', valor: 640, mes: 'outubro', status: 'aberta' },
  { n: 1044, cliente: 'Mercadinho Sol', valor: 640, mes: 'outubro', status: 'aberta', obs: 'duplicada' },
  { n: 1045, cliente: 'Studio Pilates Ana Lima', valor: 980, mes: 'outubro', status: 'aberta' },
  { n: 1046, cliente: 'João Pedro Alves', valor: 1500, mes: 'outubro', status: 'aberta' },
];
const RECEBIDO = { julho: 15240, agosto: 14230, setembro: 16870, outubro: 9420 };   // total received per month (R$)

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const reais = (v) => 'R$ ' + Number(v || 0).toLocaleString('pt-BR', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const norm = (s) => String(s || '').normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
const MESES = ['janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho', 'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro'];

// The code reads unambiguous details from the text (mentioned client, month, proper name); Jev chooses the ACTION.
const clienteDe = (t) => CLIENTES.find((c) => c.chaves.some((k) => norm(t).includes(k)));
function mesDe(t) {
  const x = norm(t);
  if (/mes passado|ultimo mes/.test(x)) return 'setembro';
  if (/este mes|esse mes|mes atual/.test(x)) return 'outubro';
  return MESES.find((m) => x.includes(norm(m))) || null;
}
function nomeProprio(t) {
  const ws = String(t).split(/\s+/);
  const seq = [];
  for (let i = 1; i < ws.length; i++) {
    const w = ws[i].replace(/[^\p{L}-]/gu, '');
    if (/^\p{Lu}/u.test(w)) seq.push(w);
    else if (seq.length && /^(da|de|do|dos|das)$/.test(w)) seq.push(w);
    else if (seq.length) break;
  }
  while (seq.length && /^(da|de|do|dos|das)$/.test(seq[seq.length - 1])) seq.pop();
  return seq.join(' ');
}
function faturaDe(t, cli, preferir) {
  const doCliente = FATURAS.filter((f) => !cli || f.cliente === cli.nome);
  const mes = mesDe(t);
  return (/duplicad/.test(norm(t)) && doCliente.find((f) => f.obs === 'duplicada'))
    || (mes && doCliente.find((f) => f.mes === mes))
    || doCliente.find((f) => preferir.includes(f.status))
    || null;
}
const fat = (f) => `#${f.n} (${esc(f.cliente)}, ${reais(f.valor)}${f.obs ? `, ${f.obs}` : ''})`;

// Each "toast" says what the app would do with the selected action.
const TOAST = {
  nova_fatura: (t, c) => `🧾 Would open a new invoice${c ? ` for <b>${esc(c.nome)}</b>` : ''}. You only need to confirm the items and amount.`,
  enviar_fatura: (t, c) => { const f = faturaDe(t, c, ['aberta', 'vencida', 'paga']); return f ? `📤 Would email invoice <b>${fat(f)}</b>, for ${f.mes}.` : '📤 Would email an invoice. Which client?'; },
  lembrete_cobranca: (t, c) => { const v = FATURAS.filter((f) => f.status === 'vencida' && (!c || f.cliente === c.nome)); const total = v.reduce((s, f) => s + f.valor, 0); return v.length ? `🔔 Would send a payment reminder to <b>${v.length} ${v.length === 1 ? 'client' : 'clients'}</b> with overdue invoices: ${v.map((f) => esc(f.cliente)).join(' and ')} (${reais(total)}).` : '🔔 No overdue invoices: no reminders to send.'; },
  marcar_paga: (t, c) => { const f = faturaDe(t, c, ['vencida', 'aberta']); return f ? `✅ Would mark invoice <b>${fat(f)}</b> as paid today.` : '✅ Would mark an invoice as paid. Which client?'; },
  cancelar_fatura: (t, c) => { const f = faturaDe(t, c, ['aberta', 'vencida']); return `🗑️ Would cancel invoice <b>${f ? fat(f) : 'selected'}</b>.`; },
  novo_cliente: (t) => { const n = nomeProprio(t); return `👤 Would open a new client record${n ? ` with the name <b>${esc(n)}</b>` : ''}.`; },
  excluir_cliente: (t, c) => `❌ Would delete the record for <b>${c ? esc(c.nome) : 'a client'}</b> and their entire invoice history.`,
  relatorio_mes: (t) => { const m = mesDe(t) || 'outubro'; return `📊 Would open the <b>${m}</b> report: ${RECEBIDO[m] != null ? `${reais(RECEBIDO[m])} received${m === 'outubro' ? ' so far' : ''}` : 'no invoices for this month'}.`; },
  exportar_contabil: (t) => { const m = mesDe(t) || 'setembro'; return `🗂️ Would export ${m} invoices and receipts to a spreadsheet for the accountant.`; },
  configurar_pix: () => '🔑 Would open the payment Pix key settings.',
  convidar_usuario: (t) => { const n = nomeProprio(t); return `✉️ Would send a system access invitation${n ? ` to <b>${esc(n)}</b>` : ''}.`; },
  nenhuma: () => '🤷 This is not a command for the Billing Dashboard, so nothing was done.',
};

const ACOES = [
  { id: 'nova_fatura', rotulo: 'New invoice', icone: '🧾', desc: 'create a new invoice for a client' },
  { id: 'enviar_fatura', rotulo: 'Send invoice', icone: '📤', desc: 'send an existing invoice to a client by email or WhatsApp' },
  { id: 'lembrete_cobranca', rotulo: 'Overdue reminders', icone: '🔔', desc: 'send payment reminders to clients with overdue invoices' },
  { id: 'marcar_paga', rotulo: 'Mark as paid', icone: '✅', desc: 'record that a client paid an invoice' },
  { id: 'cancelar_fatura', rotulo: 'Cancel invoice', icone: '🗑️', desc: 'cancel an issued invoice' },
  { id: 'novo_cliente', rotulo: 'New client', icone: '👤', desc: 'add a new client' },
  { id: 'excluir_cliente', rotulo: 'Delete client', icone: '❌', desc: 'delete a client record' },
  { id: 'relatorio_mes', rotulo: 'Monthly report', icone: '📊', desc: 'see how much was received or invoiced in a month' },
  { id: 'exportar_contabil', rotulo: 'Export for accountant', icone: '🗂️', desc: 'export invoices and receipts to a spreadsheet for the accountant' },
  { id: 'configurar_pix', rotulo: 'Pix key', icone: '🔑', desc: 'set or change the Pix payment key' },
  { id: 'convidar_usuario', rotulo: 'Invite a teammate', icone: '✉️', desc: 'give someone on the team access to the system' },
  { id: 'nenhuma', rotulo: 'None', icone: '🤷', desc: 'the sentence does not match any action in this system' },
];

const KBD = (t) => `<kbd style="font:600 11px/1 var(--mj-mono);padding:4px 7px;border-radius:6px;border:1px solid var(--mj-borda2);background:var(--mj-card2);color:var(--mj-mudo);white-space:nowrap">${t}</kbd>`;

export default {
  id: 'barra-comando',
  titulo: 'A Command Bar That Understands',
  emoji: '⌨️',
  categoria: 'imediata',
  ordem: 2,
  resumo: 'A Ctrl+K that accepts any sentence ("dun the people who owe me") and picks one of the real actions of the app, with the 3 most likely in view.',
  descricao: 'After each pause in typing, Jev chooses from the 11 actions in the billing system, or "none," and estimates whether the action is irreversible. Since the response is always an option from the list, the app never invents a command; when confidence is low, it asks instead of acting.',
  marcas: ['instant', 'closed list', 'threshold'],
  motor: 'aovivo',
  tema: { acento: '#818cf8', acento2: '#22d3ee' },
  origem: 'community: keyboard launcher and Syntax jev-chat (tools called without an LLM)',

  contexto: {
    app: 'Billing Dashboard — invoicing system for Aurora Studio (design and photography)',
    hoje: 'Tuesday, 10/20/2026',
    clientes: CLIENTES.map((c) => c.nome),
  },

  aovivo: {
    skin: 'comando',
    janela: 'Billing Dashboard · ⌘K',
    rotulo: 'Command bar',
    placeholder: 'Say what you want to do in your own words: “chase overdue invoices”, “the bakery paid”…',
    dica: 'Any sentence maps to one of the 11 system actions, or none.',
    minimo: 3,
    debounce: 300,
    velocidade: 1,
    pausa: 3300,
  },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', papel: 'destaque', titulo: 'Action',
      pergunta: 'Which billing system action does the sentence in the command bar request? Understand slang, client nicknames, and incomplete sentences. If the sentence does not match an action in the list, choose none.',
      opcoes: ACOES,
    },
    {
      id: 'irreversivel', tipo: 'noul', papel: 'alerta', titulo: 'Irreversible', rotulo: 'irreversible action', icone: '⚠️', limiar: 0.5,
      mensagem: 'Irreversible action: the app asks for confirmation first',
      pergunta: 'Does the request delete, cancel, or remove something in a way that cannot be undone later (e.g., canceling an invoice or deleting a client)?',
    },
  ],

  render(r, texto) {
    const a = r.respostas && r.respostas.acao;
    if (!a) return '';
    const probs = a.probabilities || {};
    const top = Object.entries(probs).sort((x, y) => y[1] - x[1]).slice(0, 3);
    const conf = probs[a.choice] ?? 0;
    const irrev = r.respostas.irreversivel && r.respostas.irreversivel.noul >= 0.5;
    const linhas = top.map(([id, p], i) => {
      const o = ACOES.find((x) => x.id === id) || { rotulo: id, icone: '•' };
      return `<div style="display:grid;grid-template-columns:26px minmax(0,1fr) 72px 38px auto;align-items:center;gap:10px;padding:9px 10px;border-radius:10px;${i === 0 ? 'background:color-mix(in srgb,var(--mj-acento) 16%,transparent);' : ''}">
        <span style="font-size:17px;text-align:center">${o.icone}</span>
        <span style="font-size:14px;${i === 0 ? 'font-weight:700' : 'color:var(--mj-mudo)'};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${o.rotulo}</span>
        <span style="height:6px;border-radius:99px;background:var(--mj-card2);overflow:hidden"><span style="display:block;height:100%;width:${Math.round(p * 100)}%;border-radius:99px;background:var(--mj-acento)"></span></span>
        <span style="font:600 11.5px/1 var(--mj-mono);color:var(--mj-mudo);text-align:right">${Math.round(p * 100)}%</span>
        ${KBD(i === 0 ? '↵' : '⌘' + (i + 1))}</div>`;
    }).join('');
    const cli = clienteDe(texto);
    let corpo, cor = 'var(--mj-acento)', fundo = 'var(--mj-bg3)', rodape = '';
    if (a.choice !== 'nenhuma' && conf < 0.6) {
      const [b, c] = top.map(([id]) => (ACOES.find((x) => x.id === id) || {}).rotulo);
      corpo = `🤔 I am not sure (${Math.round(conf * 100)}%). Did you mean <b>${b}</b>${c ? ` or <b>${c}</b>` : ''}? Nothing has happened yet.`;
      cor = 'var(--mj-medio)';
    } else {
      corpo = (TOAST[a.choice] || TOAST.nenhuma)(texto, cli);
      if (a.choice === 'nenhuma') cor = 'var(--mj-dim)';
      if (irrev) {
        cor = 'var(--mj-ruim)'; fundo = 'color-mix(in srgb,var(--mj-ruim) 10%,var(--mj-bg3))';
        rodape = `<div style="display:flex;gap:8px;margin-top:10px;flex-wrap:wrap"><span class="mj-chip ruim">⚠️ cannot be undone</span><span class="mj-chip">confirmation required first</span></div>`;
      }
    }
    return `<div class="mj-widget mj-painel-box" style="padding:0;overflow:hidden">
      <div style="display:flex;align-items:center;gap:10px;padding:12px 14px;border-bottom:1px solid var(--mj-borda)">
        <span style="font-size:15px">🔎</span><span style="flex:1;min-width:0;font-size:15px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(texto)}</span>${KBD('⌘K')}</div>
      <div style="padding:8px">
        <div style="font:650 10.5px/1 var(--mj-mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mj-dim);padding:6px 8px 8px">Most likely actions</div>${linhas}</div>
    </div>
    <div role="status" style="margin-top:12px;padding:13px 15px;border-radius:13px;background:${fundo};border:1px solid color-mix(in srgb,${cor} 45%,transparent);border-left:4px solid ${cor};box-shadow:var(--mj-sombra);font-size:14.5px;line-height:1.45;animation:mj-entra .35s var(--mj-ease)">
      <div style="font:650 10.5px/1 var(--mj-mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mj-dim);margin-bottom:7px">If you press ↵</div>${corpo}${rodape}</div>`;
  },

  exemplos: [
    { titulo: 'Send', texto: 'send last month\'s invoice to Joao', esperado: { acao: 'enviar_fatura', irreversivel: false } },
    { titulo: 'Collect', texto: 'chase whoever still owes me', esperado: { acao: 'lembrete_cobranca', irreversivel: false } },
    { titulo: 'Paid', texto: 'Clinica Bem-Estar paid, mark it as paid', esperado: { acao: 'marcar_paga', irreversivel: false } },
    { titulo: 'Cancel', texto: 'cancel the duplicate invoice from Mercadinho Sol', esperado: { acao: 'cancelar_fatura', irreversivel: true } },
    { titulo: 'Accountant', texto: 'the accountant asked for the September files', esperado: { acao: 'exportar_contabil', irreversivel: false } },
    { titulo: 'Pizza', texto: 'order a pizza', esperado: { acao: 'nenhuma', irreversivel: false } },
  ],
};
