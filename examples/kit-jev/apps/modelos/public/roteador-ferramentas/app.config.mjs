// Tool Router — before the LLM reads 16 tool definitions (MCP), Jev selects the one that solves the request.
// To adapt: replace TOOLS with your agent’s tools and their definition sizes in tokens, plus the sample requests.
const FERRAMENTAS = [
  { id: 'agenda_criar_evento', rotulo: 'calendar.create_event', icone: '📅', tokens: 410, desc: 'add a new calendar event: meeting, call, visit, or appointment with a date and time' },
  { id: 'agenda_consultar', rotulo: 'calendar.view_schedule', icone: '🗓️', tokens: 290, desc: 'check existing events, available times, or upcoming appointments' },
  { id: 'email_enviar', rotulo: 'email.send', icone: '✉️', tokens: 380, desc: 'write and send an email to someone' },
  { id: 'email_buscar', rotulo: 'email.search', icone: '📥', tokens: 340, desc: 'search emails by sender, reply status, or attachment' },
  { id: 'whatsapp_enviar', rotulo: 'whatsapp.send', icone: '💬', tokens: 300, desc: 'send a WhatsApp message to a contact' },
  { id: 'crm_buscar_cliente', rotulo: 'crm.search_customer', icone: '👤', tokens: 360, desc: 'look up a customer record, phone number, or purchase history' },
  { id: 'crm_atualizar_negocio', rotulo: 'crm.update_deal', icone: '📈', tokens: 450, desc: 'change a deal stage, amount, or owner in the sales pipeline' },
  { id: 'financeiro_emitir_boleto', rotulo: 'billing.issue_invoice', icone: '🧾', tokens: 520, desc: 'create a payment bill or charge for a customer' },
  { id: 'financeiro_saldo', rotulo: 'finance.account_balance', icone: '🏦', tokens: 270, desc: 'check the company account balance, statement, deposits, and withdrawals' },
  { id: 'nota_fiscal_emitir', rotulo: 'tax_invoice.issue', icone: '🧮', tokens: 610, desc: 'issue a service or product tax invoice' },
  { id: 'estoque_consultar', rotulo: 'inventory.check', icone: '📦', tokens: 310, desc: 'check stock for a product, color, or size' },
  { id: 'drive_buscar_arquivo', rotulo: 'drive.search_file', icone: '🗂️', tokens: 330, desc: 'find a contract, document, spreadsheet, or presentation in Drive' },
  { id: 'planilha_atualizar', rotulo: 'spreadsheet.update', icone: '📊', tokens: 480, desc: 'write or change values in an existing spreadsheet' },
  { id: 'suporte_abrir_chamado', rotulo: 'support.open_ticket', icone: '🛠️', tokens: 390, desc: 'open an IT ticket for an outage, defect, or blocked access' },
  { id: 'web_pesquisar', rotulo: 'web.search', icone: '🌐', tokens: 260, desc: 'search the web for current public information, news, market prices, or an address' },
  { id: 'redes_agendar_post', rotulo: 'social.schedule_post', icone: '📣', tokens: 430, desc: 'schedule or publish a post on the company’s social accounts' },
];
const NENHUMA = { id: 'nenhuma', rotulo: 'none (LLM only)', icone: '🧠', desc: 'no tool needed: the LLM answers on its own (explain, give an opinion or idea, or draft text that will not be sent)' };
const TOTAL = FERRAMENTAS.reduce((s, f) => s + f.tokens, 0); // Tokens the LLM would read if it received every tool definition.
const TOKENS = Object.fromEntries(FERRAMENTAS.map((f) => [f.id, f.tokens]));
const fmtInt = (n) => new Intl.NumberFormat('en-US').format(Math.round(n || 0));
let acumulado = { pedidos: 0, economia: 0 };

export default {
  id: 'roteador-ferramentas',
  titulo: 'Tool Router',
  emoji: '🧰',
  categoria: 'construtores',
  ordem: 50,
  resumo: 'Before the LLM reads the 16 agent tools, Jev picks the one that solves the request in about 0.3 s — and the context drops from thousands of tokens to hundreds.',
  descricao: 'An agent with many MCP tools spends thousands of tokens just reading the list and is more likely to confuse similar options. Jev reads the request and sends only the right tool to the LLM; when the task needs two tools (create and send, check and schedule), it sends both.',
  marcas: ['immediate', 'closed list'],
  motor: 'agente',
  tema: { acento: '#b5523b', acento2: '#e8b04a' },
  origem: 'TypeSafe: function-calling and skill-selection cookbooks',

  contexto: {
    empresa: 'Estúdio Lumiar, a 12-person design and marketing agency; its internal assistant has 16 tools (MCP)',
    ferramentas: FERRAMENTAS.map((f) => `${f.rotulo}: ${f.desc}`),
  },

  decisoes: [
    {
      id: 'ferramenta', tipo: 'choice', titulo: 'Tool',
      pergunta: 'Which tool solves the request? If more than one is needed, choose the FIRST one to use. Rules: add a new event → calendar.create_event; check existing events → calendar.view_schedule; send email → email.send; search email or check for a reply → email.search; WhatsApp message → whatsapp.send; report a system issue → support.open_ticket; if the LLM can answer without looking anything up or changing anything → none.',
      opcoes: [...FERRAMENTAS, NENHUMA].map((f) => ({ id: f.id, rotulo: f.rotulo, icone: f.icone, desc: f.desc })),
    },
    {
      id: 'precisa_varias', tipo: 'noul', titulo: 'Multiple tools needed', rotulo: 'multiple tools needed', icone: '🔗', tom: 'acento', limiar: 0.5,
      pergunta: 'Does the request require more than one tool in sequence (for example, create a bill AND email it to the customer; check the calendar AND schedule a meeting)?',
    },
    {
      // Hidden on screen; shown in the “LLM context” panel when the request needs two tools.
      id: 'depois', tipo: 'choice', papel: 'oculto', titulo: 'Second tool',
      pergunta: 'If the request needs a SECOND tool after the first one, which tool is it? Choose “one tool only” when a single tool is enough.',
      opcoes: [{ id: 'so_uma', rotulo: 'one tool only', desc: 'one tool is enough for this request' }, ...FERRAMENTAS.map((f) => ({ id: f.id, rotulo: f.rotulo, desc: f.desc }))],
    },
  ],

  agente: {
    modo: 'roteador',
    veredito: 'ferramenta',
    titulo: 'Internal assistant · Estúdio Lumiar',
    subtitulo: 'Jev selects the tool before the LLM reads its definition',
    rotuloPedido: 'Team request',
    placeholder: 'Enter a request (e.g. “Am I free tomorrow afternoon?”) to see which tool goes to the LLM…',
    ritmo: 2600,
  },

  // Side panel: how much LLM context the routing saves.
  aoDecidir(resp, entrada, ctx, cont) {
    const a = resp.ferramenta;
    if (!a) return '';
    const n = Object.values(cont || {}).reduce((s, x) => s + x, 0);
    if (n <= 1) acumulado = { pedidos: 0, economia: 0 }; // The demo has restarted.
    const vao = a.choice === 'nenhuma' ? [] : [a.choice];
    // Add a second tool only when both signals agree: multiple tools are needed and a valid second choice exists.
    const segunda = resp.depois && resp.depois.choice;
    if (resp.precisa_varias && resp.precisa_varias.noul >= 0.5 && TOKENS[segunda] && !vao.includes(segunda)) vao.push(segunda);
    const enviado = vao.reduce((s, id) => s + (TOKENS[id] || 0), 0);
    acumulado.pedidos++;
    acumulado.economia += TOTAL - enviado;
    const media = acumulado.economia / (acumulado.pedidos * TOTAL);
    const nomes = vao.length ? vao.map((id) => `<code>${FERRAMENTAS.find((f) => f.id === id).rotulo}</code>`).join(', ') : 'no tools (direct answer)';
    return `<div class="mj-widget mj-painel-box"><h4>LLM context <span class="tp">${FERRAMENTAS.length} tools = ${fmtInt(TOTAL)} tokens</span></h4>
<div class="mj-contadores">
<div class="mj-contador"><b>${FERRAMENTAS.length} → ${vao.length}</b><span>tools sent</span></div>
<div class="mj-contador"><b style="color:var(--mj-bom)">−${fmtInt(TOTAL - enviado)}</b><span>tokens for this request</span></div>
<div class="mj-contador"><b>${Math.round(media * 100)}%</b><span>less context across ${acumulado.pedidos} ${acumulado.pedidos === 1 ? 'request' : 'requests'}</span></div>
</div>
<p class="dim" style="font-size:12.5px;margin:10px 0 0">Sent to the LLM: ${nomes}</p></div>`;
  },

  roteiros: [
    {
      titulo: 'A day at the agency',
      pedidos: [
        { texto: 'Marca uma call com a Fernanda da Padaria Trigo Bom na quinta às 15h', esperado: { ferramenta: 'agenda_criar_evento', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'quanto a gente tem em caixa hoje?', esperado: { ferramenta: 'financeiro_saldo', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'manda um zap pro Carlos avisando que as artes saíram pra aprovação', esperado: { ferramenta: 'whatsapp_enviar', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'A Fernanda já respondeu meu e-mail do orçamento?', esperado: { ferramenta: 'email_buscar', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'Emite o boleto de R$ 1.200 da Padaria Trigo Bom e manda por e-mail pra eles', esperado: { ferramenta: 'financeiro_emitir_boleto', precisa_varias: true, depois: 'email_enviar' } },
        { texto: 'me explica a diferença entre lucro e faturamento, em 3 linhas', esperado: { ferramenta: 'nenhuma', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'Passa a negociação da Construtora Alvo pra "proposta enviada"', esperado: { ferramenta: 'crm_atualizar_negocio', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'vê se eu tenho horário livre amanhã à tarde e já marca a revisão com a Construtora Alvo', esperado: { ferramenta: 'agenda_consultar', precisa_varias: true, depois: 'agenda_criar_evento' } },
        { texto: 'o sistema de aprovação de artes tá fora do ar desde cedo 😤', esperado: { ferramenta: 'suporte_abrir_chamado', precisa_varias: false, depois: 'so_uma' } },
        { texto: 'deixa programado o post da promoção de Black Friday pra sexta às 9h', esperado: { ferramenta: 'redes_agendar_post', precisa_varias: false, depois: 'so_uma' } },
      ],
    },
  ],
};
