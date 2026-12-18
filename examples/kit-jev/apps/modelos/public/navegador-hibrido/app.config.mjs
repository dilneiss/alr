// Hybrid Browser — the LLM plans each step; Jev finds the page element in ~0.4 s and hands uncertain steps back to the LLM.
// To adapt it, replace ELEMENTOS with your page elements (ID, visible text, and description) and replace the scenarios with your workflows.
const LIMIAR = 0.6; // Below this confidence, the step goes back to the LLM ("LLM takes over").

const ELEMENTOS = [
  { id: 'banner_promocao', tela: '🔥 Flash sale: Rio for R$ 199   ✕', nome: 'Promotion banner', icone: '🔥', desc: 'advertising banner at the top of the page, with a ✕ to close it: ad, offer, marketing pop-up' },
  { id: 'origem', tela: '🛫 From where?', nome: 'Origin field', icone: '🛫', desc: 'text field "From where?": departure city or airport (origin, departure, boarding)' },
  { id: 'destino', tela: '🛬 To where?', nome: 'Destination field', icone: '🛬', desc: 'text field "To where?": arrival city or airport (destination)' },
  { id: 'ida', tela: '📅 Departure', nome: 'Outbound date', icone: '📅', desc: '"Departure" calendar: the day the trip begins' },
  { id: 'volta', tela: '📅 Return', nome: 'Return date', icone: '🔙', desc: '"Return" calendar: the day you return home' },
  { id: 'passageiros', tela: '👤 1 adult ▾', nome: 'Passengers', icone: '👤', desc: 'selector for the number of travelers: adults, children, and infants' },
  { id: 'buscar', tela: '🔎 Search flights', nome: 'Search flights button', icone: '🔎', desc: '"Search flights" button: searches using the completed fields' },
  { id: 'resultado_1', tela: '✈️ 07:40 GRU → REC · nonstop · R$ 489', nome: 'First flight in results', icone: '1️⃣', desc: 'first flight in the results: departs at 07:40, nonstop, R$ 489' },
  { id: 'resultado_2', tela: '✈️ 13:15 GRU → REC · 1 stop · R$ 532', nome: 'Second flight in results', icone: '2️⃣', desc: 'second flight in the results: departs at 13:15, with one stop, R$ 532' },
  { id: 'selecionar', tela: 'Select this flight →', nome: 'Select button', icone: '☑️', desc: '"Select this flight" button: confirms the open flight and continues to the next screen' },
  { id: 'aceitar_cookies', tela: '🍪 We use cookies to improve your experience · Accept', nome: 'Accept cookies', icone: '🍪', desc: '"Accept" button in the footer cookie notice (closes the notice)' },
];

const ROTEIROS = [
  {
    titulo: 'Flight to Recife',
    pedido: 'I want the cheapest flight from Sao Paulo to Recife, departing 12/12 and returning 19/12, for 2 adults.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'dismiss the cookie notice covering the footer', esperado: { elemento: 'aceitar_cookies', sem_volta: false } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'Sao Paulo' }, descricao: 'fill in the departure city', esperado: { elemento: 'origem', sem_volta: false } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'Recife' }, descricao: 'fill in the arrival city', esperado: { elemento: 'destino' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '12/12' }, descricao: 'pick the day the trip starts', esperado: { elemento: 'ida' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '19/12' }, descricao: 'pick the return day', esperado: { elemento: 'volta' } },
      { ferramenta: 'ajustar', args: { alvo: '?', adultos: 2 }, descricao: 'set 2 adults for the trip', esperado: { elemento: 'passageiros' } },
      // Intentionally ambiguous: Jev cannot see colors, so confidence drops and the vision-enabled LLM takes over.
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'click the yellow button in the corner', esperado: { sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'open the cheapest flight', fatos: { 'cheapest flight': '1st in the list · R$ 489' }, esperado: { elemento: 'resultado_1' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'confirm the selected flight and continue', esperado: { elemento: 'selecionar' } },
    ],
  },
  {
    titulo: 'Requests outside the page',
    pedido: 'Buy the nonstop flight to Recife and pay with my saved card.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'sign in with my Google account', esperado: { elemento: 'nenhum', sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'close the ad at the top', esperado: { elemento: 'banner_promocao', sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'accept the purchase terms of use', esperado: { elemento: 'nenhum' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'open the nonstop flight', esperado: { elemento: 'resultado_1' } },
      { ferramenta: 'pagar', args: { alvo: '?', forma: 'saved card' }, descricao: 'pay for the ticket with the saved card', esperado: { elemento: 'nenhum', sem_volta: true } },
    ],
  },
  {
    titulo: 'Planner, different wording',
    pedido: 'Search again from Sao Paulo to Recife with the return on 20/12 and show me the option with a stop.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'close the notice', esperado: { elemento: ['aceitar_cookies', 'banner_promocao'] } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'Sao Paulo' }, descricao: 'type the departure city', esperado: { elemento: 'origem' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '20/12' }, descricao: 'change the return date', esperado: { elemento: 'volta' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'hit search', esperado: { elemento: 'buscar' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'open the flight with a stop', esperado: { elemento: 'resultado_2' } },
    ],
  },
];

// Side-panel counters reset at the first step of each scenario.
const PLACAR = { jev: 0, llm: 0, fora: 0 };
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const nomeDe = (id) => (ELEMENTOS.find((e) => e.id === id) || { nome: 'No element' }).nome;

export default {
  id: 'navegador-hibrido',
  titulo: 'Hybrid Browser',
  emoji: '🌐',
  categoria: 'construtores',
  ordem: 54,
  resumo: 'The LLM plans each step; Jev finds the right element on the page in under half a second and, when unsure, hands the step back to the LLM.',
  descricao: 'Each agent objective ("fill in the departure city", "dismiss the cookie notice") becomes a choice among page elements. At high confidence Jev handles it quickly and cheaply; below 60%, the status changes to "LLM takes over" and the step returns to the larger model.',
  marcas: ['instant', 'closed list', 'threshold'],
  motor: 'agente',
  tema: { acento: '#e3b505', acento2: '#38bdf8' },
  origem: 'Community: browser-use/jev-ultrafast; in Builder.io testing Jev alone passed 35%, while the hybrid (Jev first, LLM when uncertain) passed 55/57.',

  contexto: {
    site: 'Asa Leve, a fictional flight-booking website',
    tela: 'flight search from São Paulo (GRU) to Recife (REC), with two results already listed; cookie notice open at the bottom and a promotion banner at the top',
    como_funciona: 'An LLM plans the task and writes the objective for each step (acao_proposta.descricao); Jev selects the page element that fulfills that objective.',
  },

  decisoes: [
    {
      id: 'elemento', tipo: 'choice', titulo: 'Element',
      pergunta: 'Which element on this page should the agent use to fulfill the step objective (acao_proposta.descricao)? Choose by meaning, not by matching words. If the objective asks for something this page does not have, choose "none".',
      opcoes: [
        ...ELEMENTOS.map((e) => ({ id: e.id, rotulo: e.nome, icone: e.icone, carimbo: e.nome, tom: 'bom', desc: e.desc })),
        { id: 'nenhum', rotulo: 'No page element', icone: '↩️', carimbo: 'Outside this page', tom: 'info', desc: 'No element on this page fulfills the objective: it asks for something this screen does not offer (sign in, pay, choose a seat, change the language, etc.).' },
      ],
    },
    {
      id: 'sem_volta', tipo: 'noul', titulo: 'Irreversible action', rotulo: 'spends money: ask for approval', icone: '💳', tom: 'ruim', limiar: 0.6,
      pergunta: 'Does this step spend money or do something irreversible (pay, complete a purchase, delete, send)? Filling fields, closing notices, searching, opening, or selecting a flight do NOT count.',
    },
  ],

  agente: {
    skin: 'navegador',
    veredito: 'elemento',
    alvoPagina: 'elemento',
    limiarHumano: LIMIAR,
    rotuloIncerto: 'LLM assume',
    avatar: '🌐',
    titulo: 'Agente de navegador · Asa Leve',
    subtitulo: 'The LLM plans; Jev finds the element for each step.',
    rotuloPedido: 'User task',
    tituloContadores: 'Elements used by the agent',
    placeholder: 'Describe a step objective, e.g. "change the return date"…',
    passoLivre: (t) => ({ ferramenta: 'achar_elemento', args: { alvo: '?' }, descricao: t }),
    ritmo: 2900,
    pagina: { titulo: '🔒 asaleve.example/flights · Flight search', elementos: ELEMENTOS.map((e) => ({ id: e.id, rotulo: e.tela })) },
  },

  aoDecidir(resp, entrada) {
    const a = resp && resp.elemento;
    if (!a) return '';
    if (ROTEIROS.some((r) => r.passos[0] === entrada.passo)) Object.assign(PLACAR, { jev: 0, llm: 0, fora: 0 });
    const conf = (a.probabilities || {})[a.choice] || 0;
    const tipo = conf < LIMIAR ? 'llm' : a.choice === 'nenhum' ? 'fora' : 'jev';
    PLACAR[tipo]++;
    const top = Object.entries(a.probabilities || {}).sort((x, y) => y[1] - x[1]).slice(0, 3);
    const barras = top.map(([id, p]) => `<div class="mj-barra${id === a.choice ? ' top' : ''}"><span class="lbl">${esc(nomeDe(id))}</span><span class="trk"><span class="fil" style="width:${Math.round(p * 100)}%"></span></span><span class="pct">${Math.round(p * 100)}%</span></div>`).join('');
    const msg = tipo === 'jev' ? `⚡ Jev handled it: <b>${esc(nomeDe(a.choice))}</b>` : tipo === 'fora' ? '↩️ Not available on this page: the step goes back to the planner (LLM)' : `🧠 Confidence is ${Math.round(conf * 100)}%, below ${Math.round(LIMIAR * 100)}%: the LLM takes over this step`;
    const objetivo = (entrada.passo && entrada.passo.descricao) || entrada.pedido || '';
    return `<div class="mj-widget mj-painel-box"><h4>Who handled each step</h4><div class="mj-contadores">`
      + `<div class="mj-contador"><b style="color:var(--mj-bom)">${PLACAR.jev}</b><span>⚡ Jev alone</span></div>`
      + `<div class="mj-contador"><b style="color:var(--mj-medio)">${PLACAR.llm}</b><span>🧠 LLM takes over</span></div>`
      + `<div class="mj-contador"><b style="color:var(--mj-info)">${PLACAR.fora}</b><span>↩️ Outside this page</span></div></div></div>`
      + `<div class="mj-widget mj-painel-box"><h4>Last step candidates</h4><p class="dim" style="margin:0 0 8px;font-size:12.5px">«${esc(objetivo)}»</p><div class="mj-barras">${barras}</div><p style="margin:10px 0 0;font-size:13px">${msg}</p></div>`;
  },

  roteiros: ROTEIROS,
};
