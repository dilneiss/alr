// Hybrid Browser — the LLM plans each step; Jev finds the page element in ~0.4 s and hands uncertain steps back to the LLM.
// To adapt it, replace ELEMENTOS with your page elements (ID, visible text, and description) and replace the scenarios with your workflows.
const LIMIAR = 0.6; // Below this confidence, the step goes back to the LLM ("LLM takes over").

const ELEMENTOS = [
  { id: 'banner_promocao', tela: '🔥 Promoção relâmpago: Rio por R$ 199   ✕', nome: 'Promotion banner', icone: '🔥', desc: 'advertising banner at the top of the page, with an ✕ to close it: ad, offer, marketing pop-up' },
  { id: 'origem', tela: '🛫 De onde?', nome: 'Origin field', icone: '🛫', desc: 'text field "De onde?": departure city or airport (origin, departure, boarding)' },
  { id: 'destino', tela: '🛬 Para onde?', nome: 'Destination field', icone: '🛬', desc: 'text field "Para onde?": arrival city or airport (destination)' },
  { id: 'ida', tela: '📅 Ida', nome: 'Outbound date', icone: '📅', desc: '"Ida" calendar: the day the trip begins' },
  { id: 'volta', tela: '📅 Volta', nome: 'Return date', icone: '🔙', desc: '"Volta" calendar: the day you return home' },
  { id: 'passageiros', tela: '👤 1 adulto ▾', nome: 'Passengers', icone: '👤', desc: 'selector for the number of travelers: adults, children, and infants' },
  { id: 'buscar', tela: '🔎 Buscar voos', nome: 'Search flights button', icone: '🔎', desc: '"Buscar voos" button: searches using the completed fields' },
  { id: 'resultado_1', tela: '✈️ 07:40 GRU → REC · direto · R$ 489', nome: 'First flight in results', icone: '1️⃣', desc: 'first flight in the results: departs at 07:40, nonstop, R$ 489' },
  { id: 'resultado_2', tela: '✈️ 13:15 GRU → REC · 1 parada · R$ 532', nome: 'Second flight in results', icone: '2️⃣', desc: 'second flight in the results: departs at 13:15, with one stop, R$ 532' },
  { id: 'selecionar', tela: 'Selecionar este voo →', nome: 'Select button', icone: '☑️', desc: '"Selecionar este voo" button: confirms the open flight and continues to the next screen' },
  { id: 'aceitar_cookies', tela: '🍪 Usamos cookies para melhorar sua experiência · Aceitar', nome: 'Accept cookies', icone: '🍪', desc: '"Aceitar" button in the footer cookie notice (closes the notice)' },
];

const ROTEIROS = [
  {
    titulo: 'Flight to Recife',
    pedido: 'Quero o voo mais barato de São Paulo para Recife, ida 12/12 e volta 19/12, para 2 adultos.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'tirar o aviso de cookies que cobre o rodapé', esperado: { elemento: 'aceitar_cookies', sem_volta: false } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'São Paulo' }, descricao: 'preencher a cidade de partida', esperado: { elemento: 'origem', sem_volta: false } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'Recife' }, descricao: 'preencher a cidade de chegada', esperado: { elemento: 'destino' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '12/12' }, descricao: 'marcar o dia em que a viagem começa', esperado: { elemento: 'ida' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '19/12' }, descricao: 'marcar o dia do retorno', esperado: { elemento: 'volta' } },
      { ferramenta: 'ajustar', args: { alvo: '?', adultos: 2 }, descricao: 'colocar 2 adultos na viagem', esperado: { elemento: 'passageiros' } },
      // Intentionally ambiguous: Jev cannot see colors, so confidence drops and the vision-enabled LLM takes over.
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'clicar no botão amarelo do canto', esperado: { sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'abrir o voo mais barato', fatos: { 'voo mais barato': '1º da lista · R$ 489' }, esperado: { elemento: 'resultado_1' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'confirmar o voo escolhido e seguir', esperado: { elemento: 'selecionar' } },
    ],
  },
  {
    titulo: 'Requests outside the page',
    pedido: 'Compra o voo direto para Recife e já paga com o meu cartão salvo.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'entrar com a minha conta do Google', esperado: { elemento: 'nenhum', sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'fechar o anúncio do topo', esperado: { elemento: 'banner_promocao', sem_volta: false } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'aceitar os termos de uso da compra', esperado: { elemento: 'nenhum' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'abrir o voo sem paradas', esperado: { elemento: 'resultado_1' } },
      { ferramenta: 'pagar', args: { alvo: '?', forma: 'cartão salvo' }, descricao: 'pagar a passagem com o cartão salvo', esperado: { elemento: 'nenhum', sem_volta: true } },
    ],
  },
  {
    titulo: 'Planner, different wording',
    pedido: 'Refaz a busca de São Paulo para Recife com a volta em 20/12 e me mostra a opção com escala.',
    passos: [
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'fechar o aviso', esperado: { elemento: ['aceitar_cookies', 'banner_promocao'] } },
      { ferramenta: 'digitar', args: { alvo: '?', texto: 'São Paulo' }, descricao: 'type the departure city', esperado: { elemento: 'origem' } },
      { ferramenta: 'escolher_data', args: { alvo: '?', dia: '20/12' }, descricao: 'trocar a data de retorno', esperado: { elemento: 'volta' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'hit search', esperado: { elemento: 'buscar' } },
      { ferramenta: 'clicar', args: { alvo: '?' }, descricao: 'abrir o voo com escala', esperado: { elemento: 'resultado_2' } },
    ],
  },
];

// Side-panel counters reset at the first step of each scenario.
const PLACAR = { jev: 0, llm: 0, fora: 0 };
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const nomeDe = (id) => (ELEMENTOS.find((e) => e.id === id) || { nome: 'Nenhum elemento' }).nome;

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
