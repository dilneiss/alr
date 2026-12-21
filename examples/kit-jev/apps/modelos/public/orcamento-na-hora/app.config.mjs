// Instant Quote — the customer describes a move, and a price range appears as they type.
// To adapt: replace TABELA with your prices, update the service types, extras, and examples. Jev classifies; code does the math.
const TABELA = {
  base: { residencial_pequena: 690, residencial_grande: 1590, comercial: 1890, frete_avulso: 240 },  // truck and crew dispatch
  porte: [0, 380, 950, 1900],                                                                       // surcharge by move size
  adicionais: { escada_sem_elevador: 260, itens_frageis: 190, desmontagem: 320, outra_cidade: 1450, urgente: 390 },
  faixa: [0.92, 1.15],                                                                              // margin for the customer-facing estimate
};
const NOMES = { residencial_pequena: 'small residential move', residencial_grande: 'large residential move', comercial: 'commercial move', frete_avulso: 'small-item transport' };
const PORTES = ['few items', 'small', 'medium', 'large'];
const ADICIONAIS = { escada_sem_elevador: 'Stairs without an elevator', itens_frageis: 'Fragile items', desmontagem: 'Disassembly and reassembly', outra_cidade: 'Different city', urgente: 'Urgent (within 3 days)' };
const LIMIAR_TIPO = 0.6;  // below this confidence, dim the range and ask for confirmation
const reais = (v) => 'R$ ' + Math.round(v).toLocaleString('pt-BR');
const arred = (v) => Math.round(v / 10) * 10;
const nivelDe = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 0);

export default {
  id: 'orcamento-na-hora',
  titulo: 'Instant Quote',
  emoji: '🚚',
  categoria: 'vendas',
  ordem: 26,
  resumo: 'The customer describes the job and the price range appears as they write: type, size and extras.',
  descricao: 'After each pause in typing, Jev classifies the request (service type, size, and five extras), and code calculates a price range from the company table. Jev never invents prices: it chooses from a fixed list, and uncertain requests need confirmation before becoming a quote.',
  marcas: ['instant', 'closed set', 'threshold'],
  motor: 'aovivo',
  tema: { acento: '#ea580c', acento2: '#facc15' },
  origem: 'Community idea from Greg Isenberg: instant quotes for local services.',

  contexto: {
    empresa: 'Leva&Traz Moving — residential and commercial moves, plus small-item transport in Greater São Paulo and nearby towns; nine trucks',
    servicos: 'residential moves, commercial moves, and small-item transport',
    tabela: TABELA,
  },

  aovivo: {
    skin: 'formulario',
    janela: 'Quote request · Leva&Traz WhatsApp',
    rotulo: 'Customer request',
    cabecalho: { Channel: 'WhatsApp and website form', Response: 'automatic price range' },
    placeholder: 'Describe the move as a customer would: from and to, bedrooms, floor, elevator, fragile items, date…',
    dica: 'Code calculates the price from the company table. Jev only classifies the request.',
    tituloChecklist: 'Extras found by Jev',
    velocidade: 1.5,
    pausa: 2800,
  },

  decisoes: [
    {
      id: 'tipo', tipo: 'choice', papel: 'destaque', titulo: 'Service type',
      pergunta: 'What service is the customer requesting? Rules: entire home or apartment with up to two bedrooms → small residential move; three or more bedrooms → large residential move; office, store, clinic, or business → commercial move; only one to five separate pieces of furniture or appliances, without moving a whole home → small-item transport; if the message asks for neither a move nor transport (job inquiry, complaint, or question without a request) → none.',
      opcoes: [
        { id: 'frete_avulso', rotulo: 'Small-item transport', icone: '📦', cor: '#38bdf8', desc: 'transport one to five separate items (furniture or appliances), not an entire home' },
        { id: 'residencial_pequena', rotulo: 'Small residential move', icone: '🏠', cor: '#34d399', desc: 'full move from a studio, one-bedroom, or two-bedroom home or apartment' },
        { id: 'residencial_grande', rotulo: 'Large residential move', icone: '🏡', cor: '#a78bfa', desc: 'full move from a home or apartment with three or more bedrooms, a large multi-story home, or a penthouse' },
        { id: 'comercial', rotulo: 'Commercial move', icone: '🏢', cor: '#fbbf24', desc: 'move an office, store, clinic, or business (workstations, files, equipment)' },
        { id: 'nenhum', rotulo: 'Not a quote request', icone: '💬', cor: '#94a3b8', desc: 'not requesting a move or transport: job inquiry, complaint, praise, or general question' },
      ],
    },
    {
      id: 'porte', tipo: 'score', papel: 'medidor', titulo: 'Move size',
      pergunta: 'How much needs to be transported, based on the customer’s description?',
      niveis: [
        { rotulo: PORTES[0], desc: 'one to five separate items: fits in a utility vehicle' },
        { rotulo: PORTES[1], desc: 'studio or one-bedroom apartment: one small truck' },
        { rotulo: PORTES[2], desc: 'two- or three-bedroom home, or an office with up to 10 people: one box truck' },
        { rotulo: PORTES[3], desc: 'home with four or more bedrooms, or business with over 10 people: two trucks' },
      ],
    },
    { id: 'escada_sem_elevador', tipo: 'noul', papel: 'checklist', tom: 'medio', rotulo: `${ADICIONAIS.escada_sem_elevador} · +${reais(TABELA.adicionais.escada_sem_elevador)}`, pergunta: 'At either location, will furniture need to go up or down stairs because there is no elevator?' },
    { id: 'itens_frageis', tipo: 'noul', papel: 'checklist', tom: 'medio', rotulo: `${ADICIONAIS.itens_frageis} · +${reais(TABELA.adicionais.itens_frageis)}`, pergunta: 'Are there fragile or high-value items that need special packing (large TV, mirror, glass, piano, chandelier, fine china, server, or computer)? Refrigerators, stoves, sofas, beds, and ordinary boxes do not count.' },
    { id: 'desmontagem', tipo: 'noul', papel: 'checklist', tom: 'medio', rotulo: `${ADICIONAIS.desmontagem} · +${reais(TABELA.adicionais.desmontagem)}`, pergunta: 'Does the customer say any furniture needs to be taken apart and reassembled (wardrobe, bookcase, workstations, bed)?' },
    { id: 'outra_cidade', tipo: 'noul', papel: 'checklist', tom: 'medio', rotulo: `${ADICIONAIS.outra_cidade} · +${reais(TABELA.adicionais.outra_cidade)}`, pergunta: 'Are the pickup and destination in different cities?' },
    { id: 'urgente', tipo: 'noul', papel: 'checklist', tom: 'medio', rotulo: `${ADICIONAIS.urgente} · +${reais(TABELA.adicionais.urgente)}`, pergunta: 'Does the customer need service today, tomorrow, or within the next three days, or say it is urgent?' },
  ],

  // Top panel: calculate the price range from TABELA; Jev never supplies a number.
  render(r, texto, ctx) {
    const T = ctx.tabela || TABELA;
    const R = r.respostas || {};
    const tipo = R.tipo && R.tipo.choice;
    if (!tipo) return '';
    const conf = (R.tipo.probabilities || {})[tipo] || 0;
    const caixa = (corpo) => `<div class="mj-widget mj-painel-box" style="border-color:color-mix(in srgb,var(--mj-acento) 45%,transparent)"><h4>Estimated quote <span class="tp">calculated from the code table</span></h4>${corpo}</div>`;
    if (tipo === 'nenhum') {
      return caixa('<div class="mj-alerta-box ok" style="background:var(--mj-card);border-color:var(--mj-borda2)"><span class="ic">💬</span><div><b>Not a moving request.</b><div class="dim" style="font-size:12.5px">No automatic price: this message goes to a human agent.</div></div></div>');
    }
    const nivel = nivelDe(R.porte);
    const linhas = [[`Base · ${NOMES[tipo]}`, T.base[tipo] || 0], [`Size · ${PORTES[nivel]}`, T.porte[nivel] || 0]];
    for (const [id, valor] of Object.entries(T.adicionais)) if (R[id] && R[id].noul >= 0.5) linhas.push([ADICIONAIS[id] || id, valor]);
    const total = linhas.reduce((s, l) => s + l[1], 0);
    const min = arred(total * T.faixa[0]), max = arred(total * T.faixa[1]);
    const lista = linhas.map(([rot, v], i) => `<div style="display:flex;justify-content:space-between;gap:10px;padding:4px 0;border-bottom:1px dashed var(--mj-borda)"><span class="${i > 1 ? '' : 'dim'}">${i > 0 ? '+ ' : ''}${rot}</span><span class="mj-num">${reais(v)}</span></div>`).join('');
    const incerto = conf < LIMIAR_TIPO;
    const aviso = incerto
      ? `<div style="margin-top:10px"><span class="mj-chip medio">⚠ uncertain service type (${Math.round(conf * 100)}%): confirm with the customer before sending</span></div>`
      : `<div class="mj-card-analise" style="margin-top:10px;padding:10px;font-size:13px"><span class="dim">Suggested reply:</span> Based on your description, the estimate is between <b>${reais(min)}</b> and <b>${reais(max)}</b>. Would you like to schedule a free site visit to confirm the price?</div>`;
    return caixa(`<div style="display:flex;align-items:baseline;gap:10px;flex-wrap:wrap"><span class="mj-num" style="font-size:32px;font-weight:800;color:var(--mj-acento2);${incerto ? 'opacity:.6' : ''}">${reais(min)}–${max.toLocaleString('pt-BR')}</span><span class="mj-chip acento">${Math.round(conf * 100)}% service-type confidence</span></div><div style="margin-top:8px;font-size:13px">${lista}</div>${aviso}`);
  },

  exemplos: [
    {
      titulo: 'One-bedroom apartment',
      texto: 'Oi, boa tarde! Vou mudar de um apê de 1 quarto na Vila Mariana pra Saúde, aqui em São Paulo mesmo, no mês que vem. O prédio de lá tem 3 andares e não tem elevador 😩 Tenho geladeira, fogão, cama de casal, sofá, máquina de lavar e umas 20 caixas. O guarda-roupa vai ter que desmontar.',
      esperado: { tipo: 'residencial_pequena', porte: [1, 2], escada_sem_elevador: true, itens_frageis: false, desmontagem: true, outra_cidade: false, urgente: false },
    },
    {
      titulo: 'Small move for tomorrow',
      texto: 'Bom dia! Preciso levar só uma máquina de lavar e um sofá de 3 lugares da casa da minha mãe pra minha, no mesmo bairro, em Guarulhos. Dá pra ser amanhã cedo? As duas casas são térreas.',
      esperado: { tipo: 'frete_avulso', porte: 0, escada_sem_elevador: false, itens_frageis: false, desmontagem: false, outra_cidade: false, urgente: true },
    },
    {
      titulo: 'Whole office',
      texto: 'Olá, somos um escritório de contabilidade com 14 pessoas e vamos sair de Campinas para Valinhos daqui a dois meses. São 14 estações de trabalho que precisam ser desmontadas, 2 servidores, arquivos de aço e uma TV de 65 polegadas na sala de reunião.',
      esperado: { tipo: 'comercial', porte: 3, escada_sem_elevador: false, itens_frageis: true, desmontagem: true, outra_cidade: true, urgente: false },
    },
    {
      titulo: 'House with a piano',
      texto: 'Vamos mudar de uma casa de 4 quartos em Sorocaba para um apartamento em Santos, em janeiro. Temos um piano de armário, dois lustres de cristal e muita louça. Os móveis vão inteiros, sem desmontar, e o prédio novo tem elevador de serviço.',
      esperado: { tipo: 'residencial_grande', porte: 3, escada_sem_elevador: false, itens_frageis: true, desmontagem: false, outra_cidade: true, urgente: false },
    },
    {
      titulo: 'Not a moving job',
      texto: 'Boa tarde, vocês estão contratando ajudante? Tenho 3 anos de experiência com mudança e moro em Osasco.',
      esperado: { tipo: 'nenhum', escada_sem_elevador: false, itens_frageis: false, desmontagem: false, outra_cidade: false, urgente: false },
    },
  ],
};
