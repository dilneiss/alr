// Live ENEM Essay Review — while a student writes a paragraph, Jev checks the thesis, supporting references, and all five intervention elements.
// To adapt: change the topic, yes/no questions (your rubric), and sample paragraphs.
// Use objective checks on one paragraph at a time; Jev is less reliable at holistic scoring of long essays. The code sums the points.

const ELEMENTOS = [
  { id: 'agente', rotulo: 'agent' },
  { id: 'acao', rotulo: 'action' },
  { id: 'meio', rotulo: 'method' },
  { id: 'finalidade', rotulo: 'purpose' },
  { id: 'detalhamento', rotulo: 'detail' },
];
const TEMA = 'Ways to reduce food waste in Brazil';

export default {
  id: 'redacao-enem',
  titulo: 'Essay Grading Live',
  emoji: '✍️',
  categoria: 'educacao',
  ordem: 70,
  resumo: 'As the student writes, every paragraph is checked: is there a thesis? supporting references? does the proposal have all 5 required elements?',
  descricao: 'Whenever you pause typing, Jev rereads the paragraph and answers eight objective questions at once in under half a second. It does not grade the entire essay; it reports what is present, and the code adds the points for ENEM Competency 5.',
  marcas: ['immediate', 'closed list'],
  motor: 'aovivo',
  tema: { acento: '#1d4ed8', acento2: '#dc2626', modo: 'claro', fonte: 'serif' },
  origem: 'IDEAS-100-APPS #70 — objective checks, one paragraph at a time',

  contexto: {
    tema: TEMA,
    tipo_de_texto: 'An argumentative ENEM essay, reviewed one paragraph at a time (introduction, body, or conclusion).',
    proposta_de_intervencao: 'A complete intervention proposal has five elements: agent (who acts), action (what they do), method (how they do it), purpose (why), and detail (one extra fact about an element).',
  },

  aovivo: {
    skin: 'papel',
    janela: 'Essay worksheet',
    rotulo: 'Essay paragraph',
    cabecalho: { Topic: TEMA, 'How to use': 'one paragraph at a time: introduction, body, or conclusion' },
    placeholder: 'Write one paragraph of your essay…',
    dica: 'Jev rereads the paragraph after each pause and checks objective criteria only.',
    velocidade: 2.2,
    pausa: 2800,
    tituloChecklist: 'What Jev checks in this paragraph',
  },

  decisoes: [
    {
      id: 'c5', tipo: 'choice', papel: 'destaque', titulo: 'Competency 5 · intervention proposal',
      pergunta: 'ENEM Competency 5 (intervention proposal) in this paragraph. The five elements are: agent (who acts), action (what they do), method (how), purpose (why), and detail (an extra fact about an element). Complete = all five are present; partial = an action is proposed but at least one element is missing; absent = no action is proposed (common in introductions and body paragraphs).',
      opcoes: [
        { id: 'completa', rotulo: 'Complete proposal', icone: '🏅', cor: '#16a34a', desc: 'all five elements are present: agent, action, method, purpose, and detail' },
        { id: 'parcial', rotulo: 'Partial proposal', icone: '🧩', cor: '#d97706', desc: 'an action is proposed, but at least one of the five elements is missing' },
        { id: 'ausente', rotulo: 'No proposal', icone: '📄', cor: '#64748b', desc: 'the paragraph does not propose an action to address the problem' },
      ],
    },
    { id: 'tese', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Thesis: a viewpoint with reasons', pergunta: 'Does this paragraph state the essay’s thesis: the author’s view of the problem and the causes they will defend (for example, “this situation is caused by X and Y”)? Merely repeating the topic, speaking generally, or proposing a solution is not a thesis.' },
    { id: 'repertorio', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Cultural reference', pergunta: 'Does this paragraph use a cultural reference, such as naming a law, the Constitution, a sourced statistic, an author, a work, or a historical event?' },
    { id: 'agente', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Agent: who will act', pergunta: 'Does the paragraph propose an action to address the problem AND say WHO should carry it out (the agent: government, agencies, schools, media, businesses, NGOs, or families)? Answer no if no action is proposed.' },
    { id: 'acao', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Action: what to do', pergunta: 'Does the paragraph state WHAT should be done to address the problem (a concrete action)? Describing the problem or saying only that “measures are needed” does not count.' },
    { id: 'meio', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Method: how to do it', pergunta: 'Does the proposal explain HOW the action will be carried out (for example, through campaigns, partnerships, or workshops)? Answer no if no proposal is present.' },
    { id: 'finalidade', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Purpose: why', pergunta: 'Does the proposal state WHY the action will be carried out, the intended outcome (for example, “so that” or “with the goal of”)? Answer no if no proposal is present.' },
    { id: 'detalhamento', tipo: 'noul', papel: 'checklist', tom: 'bom', rotulo: 'Detail for one element', pergunta: 'Does the proposal add a detail about the agent, action, method, or purpose (for example, who leads it, where, how often, or a specific example)? Answer no if no proposal is present.' },
  ],

  // Top panel: the code adds 40 points for each present element of Competency 5.
  render(r) {
    const R = r.respostas || {};
    if (!R.c5) return '';
    const presentes = ELEMENTOS.filter((e) => R[e.id] && R[e.id].noul >= 0.5);
    const pontos = presentes.length * 40;
    const chips = ELEMENTOS.map((e) => {
      const ok = presentes.includes(e);
      return `<span class="mj-chip ${ok ? 'bom' : ''}" style="${ok ? '' : 'opacity:.55'}">${ok ? '✓' : '○'} ${e.rotulo}</span>`;
    }).join('');
    const nota = R.c5.choice === 'ausente'
      ? '<div class="dim" style="font-size:12.5px;margin-top:8px">This paragraph has no proposal, which is common in introductions and body paragraphs. The proposal usually appears in the conclusion.</div>'
      : `<div class="dim" style="font-size:12.5px;margin-top:8px">${presentes.length === 5 ? 'All five elements are present.' : `Missing: ${ELEMENTOS.filter((e) => !presentes.includes(e)).map((e) => e.rotulo).join(', ')}.`}</div>`;
    return `<div class="mj-widget mj-painel-box" style="border-color:color-mix(in srgb,var(--mj-acento) 40%,transparent)"><h4>Intervention proposal <span class="tp">points added by code</span></h4>`
      + `<div style="display:flex;align-items:baseline;gap:10px;flex-wrap:wrap"><span class="mj-num" style="font-size:34px;font-weight:800;color:var(--mj-acento)">${pontos}</span><span class="dim">out of 200 for Competency 5 · ${presentes.length} of 5 elements × 40</span></div>`
      + `<div style="display:flex;flex-wrap:wrap;gap:6px;margin-top:8px">${chips}</div>${nota}</div>`;
  },

  exemplos: [
    {
      titulo: 'Introduction without a thesis',
      texto: 'Hoje em dia, o desperdício de alimentos é um assunto muito discutido na sociedade. Muitas pessoas falam sobre esse tema na televisão e na internet, e cada um tem uma opinião diferente. Por isso, é importante falar sobre esse assunto.',
      esperado: { c5: 'ausente', tese: false, repertorio: false, agente: false, acao: false, meio: false, finalidade: false, detalhamento: false },
    },
    {
      titulo: 'Introduction with a thesis',
      texto: 'A Constituição Federal de 1988 garante a alimentação como direito social de todos os brasileiros. Na prática, porém, toneladas de comida em bom estado vão para o lixo todos os dias, enquanto muitas famílias não têm o que comer. Esse cenário é causado, sobretudo, pela falta de educação para o consumo consciente e pela ausência de incentivos à doação de alimentos.',
      esperado: { c5: 'ausente', tese: true, repertorio: true, agente: false, acao: false, meio: false, finalidade: false, detalhamento: false },
    },
    {
      titulo: 'Incomplete conclusion',
      texto: 'Dessa forma, é preciso que os supermercados doem mais alimentos, para que a comida chegue a quem precisa.',
      esperado: { c5: 'parcial', tese: false, repertorio: false, agente: true, acao: true, meio: false, finalidade: true, detalhamento: false },
    },
    {
      titulo: 'Complete conclusion',
      texto: 'Portanto, cabe às secretarias municipais de educação incluir aulas de consumo consciente no currículo das escolas públicas, por meio de oficinas práticas de aproveitamento integral dos alimentos, a fim de formar cidadãos que comprem e cozinhem sem desperdício. Essas oficinas, conduzidas por nutricionistas da rede pública, podem envolver também as famílias dos alunos.',
      esperado: { c5: 'completa', tese: false, repertorio: false, agente: true, acao: true, meio: true, finalidade: true, detalhamento: true },
    },
  ],
};
