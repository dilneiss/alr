// Open Answer Grader — checks which answer-key points appear in each student's response.
// To adapt: replace the sample question, three answer-key points, yes/no questions, and sample responses.
// Code totals the points; the teacher reviews only low-confidence cases or disagreements with the grade.

const PONTOS = [
  { id: 'p1_luz', curto: 'sunlight', texto: 'the plant uses energy from sunlight' },
  { id: 'p2_alimento', curto: 'food/glucose', texto: 'the plant makes its own food (glucose, a sugar) from carbon dioxide and water' },
  { id: 'p3_oxigenio', curto: 'oxygen', texto: 'photosynthesis releases oxygen into the air' },
];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const cobertos = (resp) => PONTOS.filter((p) => resp[p.id] && resp[p.id].noul >= 0.5);
const LIMIAR_PROFESSOR = 0.75; // Below this confidence, send the response to the teacher.

export default {
  id: 'corretor-respostas',
  titulo: 'Open Answer Grader',
  emoji: '📝',
  categoria: 'educacao',
  ordem: 69,
  resumo: 'Every open answer is checked point by point against the answer key: complete, partial or incomplete, and the teacher only reviews the uncertain ones.',
  descricao: 'For each student response, Jev checks whether each key answer point is present and assigns a level. Code totals the points and compares them with the grade; low confidence or a disagreement sends the response to the teacher for review.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#12b886', acento2: '#ffd43b' },
  origem: 'IDEAS-100-APPS #69 — written or spoken: was each key answer point covered?',

  contexto: {
    turma: '6º ano A — Ciências, Colégio Ipê Amarelo (fictício)',
    pergunta: 'Explique o que é a fotossíntese e por que ela é importante para a vida na Terra.',
    gabarito: PONTOS.map((p, i) => `ponto ${i + 1}: ${p.texto}`),
    criterio: 'Assess the idea, not exact wording: "food" can mean nutrients, "sugar" can mean glucose, and "lets out" can mean releases; grammar errors do not lose points.',
  },

  decisoes: [
    {
      id: 'nota', tipo: 'choice', titulo: 'Grade',
      pergunta: 'How many of these three key answer points does the student response cover? (1) the plant uses sunlight; (2) the plant makes its own food (glucose, a sugar); (3) photosynthesis releases oxygen into the air. Complete = all three; partial = one or two; incomplete = none.',
      opcoes: [
        { id: 'completa', rotulo: 'Complete', icone: '✅', cor: '#34d399', desc: 'covers all three points: sunlight, making its own food (glucose), and releasing oxygen' },
        { id: 'parcial', rotulo: 'Partial', icone: '🟡', cor: '#fbbf24', desc: 'covers one or two points, with at least one missing' },
        { id: 'incompleta', rotulo: 'Incomplete', icone: '❌', cor: '#f87171', desc: 'covers none of the three points: incorrect, off-topic, "I do not know," or blank' },
      ],
    },
    {
      id: 'p1_luz', tipo: 'noul', titulo: 'Point 1: sunlight', rotulo: 'sunlight', icone: '☀️', tom: 'bom',
      pergunta: 'Does the response say that the plant uses sunlight (light energy) for photosynthesis?',
    },
    {
      id: 'p2_alimento', tipo: 'noul', titulo: 'Point 2: makes food', rotulo: 'makes its own food', icone: '🍬', tom: 'bom',
      pergunta: 'Does the response say that the plant MAKES its own food (glucose, sugar, or "food")? Taking nutrients from soil, drinking water, or "breathing" does not count.',
    },
    {
      id: 'p3_oxigenio', tipo: 'noul', titulo: 'Point 3: releases oxygen', rotulo: 'releases oxygen', icone: '🌬️', tom: 'bom',
      pergunta: 'Does the response say that the plant releases oxygen into the air?',
    },
  ],

  fluxo: {
    colunas: 'nota',
    rotuloItem: 'Student response',
    lote: 4,
    ritmo: 3800,
    humano: { limiar: LIMIAR_PROFESSOR, rotulo: 'Teacher review', icone: '🧑‍🏫' },
    cartao: { titulo: 'student', subtitulo: 'class', texto: 'response', avatar: 'avatar' },
    entrada: { placeholder: 'Enter a student response about photosynthesis to see the point-by-point grade…', botao: 'Grade' },
    rotuloFila: 'Responses to review',
    rotuloFeitos: 'responses',
  },
  textoItem: (it) => it.resposta,

  // Code totals the points; a disagreement with the grade should be reviewed by the teacher.
  cartaoExtra(item, resp) {
    const ok = cobertos(resp);
    const falta = PONTOS.filter((p) => !ok.includes(p)).map((p) => p.curto);
    const pelaSoma = ok.length === 3 ? 'completa' : ok.length === 0 ? 'incompleta' : 'parcial';
    let h = `<span class="mj-chip info" title="Code total from the three yes/no checks">${ok.length}/3 points</span>`;
    if (falta.length && ok.length) h += ` <span class="mj-chip" title="Answer-key points not found">missing: ${esc(falta.join(', '))}</span>`;
    if (resp.nota && resp.nota.choice && resp.nota.choice !== pelaSoma) h += ' <span class="mj-chip medio" title="Jev’s grade and the point total disagree; the teacher should review it">⚠ review</span>';
    return h;
  },
  aoDecidir(item, resp, extra) {
    if (!resp.nota) return;
    extra.total = (extra.total || 0) + 1;
    extra.pontos = (extra.pontos || 0) + cobertos(resp).length;
    const conf = Math.max(...Object.values(resp.nota.probabilities || { x: 0 }));
    if (conf < LIMIAR_PROFESSOR) extra.revisar = (extra.revisar || 0) + 1;
    if (resp.nota.choice === 'completa') extra.completas = (extra.completas || 0) + 1;
  },
  resumoExtra(extra) {
    const t = extra.total || 0;
    if (!t) return [];
    return [
      { rotulo: 'class average', valor: `${(extra.pontos / t).toFixed(1)} of 3 points` },
      { rotulo: 'complete', valor: `${extra.completas || 0} of ${t}` },
      { rotulo: 'teacher review', valor: `${extra.revisar || 0}` },
    ];
  },

  dados: [
    { id: 'c1', aluno: 'Rafaela Nogueira', turma: '6º A', avatar: '👧', resposta: 'A fotossíntese é quando a planta usa a luz do sol pra transformar gás carbônico e água em glicose, que é o alimento dela. E ela solta oxigênio, que a gente respira.', esperado: { nota: 'completa', p1_luz: true, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c2', aluno: 'Caio Brandão', turma: '6º A', avatar: '👦', resposta: 'É quando a planta fabrica a própria comida.', esperado: { nota: 'parcial', p1_luz: false, p2_alimento: true, p3_oxigenio: false } },
    { id: 'c3', aluno: 'Yasmin Prado', turma: '6º A', avatar: '👩', resposta: 'As plantas respiram gás carbônico e soltam oxigênio, por isso são importantes.', esperado: { nota: 'parcial', p1_luz: false, p2_alimento: false, p3_oxigenio: true } },
    { id: 'c4', aluno: 'Benício Lopes', turma: '6º A', avatar: '🧒', resposta: 'A planta pega a luz do sol e faz o alimento dela.', esperado: { nota: 'parcial', p1_luz: true, p2_alimento: true, p3_oxigenio: false } },
    { id: 'c5', aluno: 'Lívia Antunes', turma: '6º A', avatar: '😶', resposta: 'Não sei.', esperado: { nota: 'incompleta', p1_luz: false, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c6', aluno: 'Joaquim Sales', turma: '6º A', avatar: '👦', resposta: 'fotossintese é a planta se alimentando da terra pelas raizes', esperado: { nota: 'incompleta', p1_luz: false, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c7', aluno: 'Clara Vasconcelos', turma: '6º A', avatar: '👧', resposta: 'Com a energia da luz, a planta junta água e gás carbônico e produz açúcar. Nesse processo sai oxigênio pro ambiente. Sem isso não teria oxigênio pra gente.', esperado: { nota: 'completa', p1_luz: true, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c8', aluno: 'Samuel Freitas', turma: '6º A', avatar: '🧑', resposta: 'é importante pq produz oxigênio pros animais e pras pessoas', esperado: { nota: 'parcial', p1_luz: false, p2_alimento: false, p3_oxigenio: true } },
    { id: 'c9', aluno: 'Marina Toledo', turma: '6º A', avatar: '👩‍🦰', resposta: 'A planta usa o sol, a água e o ar para crescer.', esperado: { nota: 'parcial', p1_luz: true, p3_oxigenio: false } },
    { id: 'c10', aluno: 'Otávio Rezende', turma: '6º A', avatar: '🤓', resposta: 'Processo em que os vegetais convertem energia luminosa em energia química (glicose), a partir de CO2 e H2O, liberando O2.', esperado: { nota: 'completa', p1_luz: true, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c11', aluno: 'Pietra Gonçalves', turma: '6º A', avatar: '👧', resposta: 'É quando a planta bebe água pela raiz.', esperado: { nota: 'incompleta', p1_luz: false, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c12', aluno: 'Lorenzo Batista', turma: '6º A', avatar: '👦', resposta: 'A planta faz fotossíntese de dia com a luz e de noite ela respira.', esperado: { nota: 'parcial', p1_luz: true, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c13', aluno: 'Esther Cardoso', turma: '6º A', avatar: '👩', resposta: 'fotosintese e qnd a planta usa a luz pra fazer comida e libera oxigenio', esperado: { nota: 'completa', p1_luz: true, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c14', aluno: 'Vicente Moraes', turma: '6º A', avatar: '🧒', resposta: 'É a planta transformando a luz em comida.', esperado: { nota: 'parcial', p1_luz: true, p2_alimento: true, p3_oxigenio: false } },
    { id: 'c15', aluno: 'Antonella Ramos', turma: '6º A', avatar: '👧', resposta: 'Ela é importante porque sem ela as plantas morrem.', esperado: { nota: 'incompleta', p1_luz: false, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c16', aluno: 'Henrique Pacheco', turma: '6º A', avatar: '👦', resposta: 'Na fotossíntese a planta absorve gás carbônico e libera oxigênio, usando a luz do sol.', esperado: { nota: 'parcial', p1_luz: true, p2_alimento: false, p3_oxigenio: true } },
    { id: 'c17', aluno: 'Sarah Monteiro', turma: '6º A', avatar: '👩‍🦱', resposta: 'A planta produz glicose, que serve de energia pra ela, e o oxigênio vai pro ar.', esperado: { nota: 'parcial', p1_luz: false, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c18', aluno: 'Bento Aguiar', turma: '6º A', avatar: '🧑', resposta: 'é tipo um painel solar: a folha capta luz e transforma em energia pra planta, e o resto vira oxigênio', esperado: { p1_luz: true, p3_oxigenio: true } },
    { id: 'c19', aluno: 'Melissa Duarte', turma: '6º A', avatar: '👧', resposta: 'É o processo em que a planta faz o oxigênio que respiramos, usando a luz do Sol, e guarda energia em forma de açúcar.', esperado: { nota: 'completa', p1_luz: true, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c20', aluno: 'Gael Siqueira', turma: '6º A', avatar: '👦', resposta: 'A fotossíntese acontece nas raízes e serve para a planta pegar os nutrientes do solo.', esperado: { nota: 'incompleta', p1_luz: false, p2_alimento: false, p3_oxigenio: false } },
    { id: 'c21', aluno: 'Aurora Bezerra', turma: '6º A', avatar: '👩', resposta: 'A planta pega o sol e o gás carbônico do ar e produz o próprio alimento, por isso ela não precisa comer como a gente.', esperado: { nota: 'parcial', p1_luz: true, p2_alimento: true, p3_oxigenio: false } },
    { id: 'c22', aluno: 'Nicolas Paiva', turma: '6º A', avatar: '🧒', resposta: 'Serve pra planta produzir oxigênio e glicose, mas não lembro do resto.', esperado: { nota: 'parcial', p1_luz: false, p2_alimento: true, p3_oxigenio: true } },
    { id: 'c23', aluno: 'Luna Figueiredo', turma: '6º A', avatar: '🤔', resposta: 'acho que tem a ver com a luz e com o oxigênio, mas não sei se a planta solta ou se ela pega o oxigênio', esperado: { p2_alimento: false } },
    { id: 'c24', aluno: 'Davi Lucca', turma: '6º A', avatar: '👦', resposta: 'A planta faz o contrário da gente: pega o que a gente solta e solta o que a gente pega.', esperado: { p1_luz: false, p2_alimento: false } },
  ],
};
