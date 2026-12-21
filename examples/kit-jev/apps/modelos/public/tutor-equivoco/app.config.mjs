// Tutor that Diagnoses the Misconception — reads each student's answer and says WHICH wrong idea explains it, with the next right exercise.
// To adapt: replace the question and the correct answer (contexto), the known misconceptions (options), and each one's exercise (EXERCICIOS).
// In mathematics, the code does the math: it checks whether the answer is correct and Jev only says which misconception explains it.

const EXERCICIOS = {
  distancia_do_sol: { curto: '📘 Christmas in Lisbon vs. Porto Alegre', longo: 'If distance explained the seasons, both hemispheres would have summer at the same time. Compare the Christmas temperatures in Lisbon and Porto Alegre.' },
  sol_mais_forte: { curto: '📘 Flashlight: straight vs. angled', longo: 'Shine a flashlight straight at graph paper, then at an angle: the same light spreads out and warms each square less.' },
  clima_nuvens: { curto: '📘 Daylight hours: June vs. December', longo: 'Compare a table of sunrise and sunset times in Curitiba in June and December: day length changes, with or without clouds.' },
  inclinacao_eixo: { curto: '🚀 Challenge: what if there were no tilt?', longo: 'What would happen to the seasons if Earth’s axis were not tilted?' },
  outro: { curto: '🗣️ Review with the teacher', longo: 'Work through the question with a partner, using a globe and a flashlight, before trying a new exercise.' },
};
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'tutor-equivoco',
  titulo: 'A Tutor That Diagnoses the Mistake',
  emoji: '🌍',
  categoria: 'educacao',
  ordem: 68,
  resumo: 'The teacher pastes the class answers and each one lands in the lane of the misconception that explains it, with the right next exercise for that student.',
  descricao: 'Jev does not grade students: it selects the known misconception that best explains each answer from a closed list. Ambiguous answers go to the teacher, and code calculates class statistics, including correct answers and the most common misconception.',
  marcas: ['high volume', 'closed list', 'confidence threshold'],
  motor: 'fluxo',
  tema: { acento: '#f9c74f', acento2: '#43aa8b' },
  origem: 'IDEAS-100-APPS #68 — a fractions probe: 7/8 answers were correct; the only mistake was the one requiring a calculation',

  contexto: {
    turma: '7th grade, class B — Science, Monte Azul State School (fictional)',
    pergunta: 'Why is it summer in Brazil when it is winter in Europe?',
    resposta_certa: 'Earth’s axis is tilted (about 23.5°). In December, the Southern Hemisphere receives more direct sunlight and has longer days; the Northern Hemisphere receives sunlight at an angle. It is the opposite in June. The distance from the Sun barely changes and does not explain the seasons.',
  },

  decisoes: [
    {
      id: 'equivoco', tipo: 'choice', titulo: 'Misconception',
      pergunta: 'Which idea does the student use to explain why it is summer in Brazil when it is winter in Europe? Rule: if the answer mentions Earth’s tilted axis (or that each hemisphere receives more direct sunlight during part of the year), choose the tilt option even if another idea is also mentioned.',
      opcoes: [
        { id: 'distancia_do_sol', rotulo: 'Distance from the Sun', icone: '🪐', cor: '#fb923c', desc: 'Earth, Brazil or Europe is closer to or farther from the Sun (oval orbit, "farther from the Sun")' },
        { id: 'sol_mais_forte', rotulo: 'Stronger Sun', icone: '🔥', cor: '#f87171', desc: 'the Sun itself changes: "heats more", "shines brighter" or "gives off more heat" at a certain time of year or in a certain place' },
        { id: 'clima_nuvens', rotulo: 'Weather and clouds', icone: '🌧️', cor: '#60a5fa', desc: 'explains it through weather or geography: clouds, rain, snow, wind, ocean, forests, frozen poles or "Brazil is tropical"' },
        { id: 'inclinacao_eixo', rotulo: 'Tilted axis ✔', icone: '🌍', cor: '#34d399', desc: 'correct answer: Earth’s axis is tilted, so each hemisphere receives more direct sunlight (or longer daylight) during part of the year' },
        { id: 'outro', rotulo: 'Other / no cause', icone: '❔', cor: '#94a3b8', desc: 'confuses it with day and night (rotation), says the Sun revolves around Earth, guesses, says "I do not know" or gives no cause' },
      ],
    },
    {
      id: 'mistura', tipo: 'noul', titulo: 'Mixed ideas', rotulo: 'mixes in a misconception', icone: '🧩', tom: 'medio', limiar: 0.6,
      pergunta: 'Does the answer mention Earth’s tilted axis AND an incorrect idea (distance from the Sun, a stronger Sun or weather)? If it does not mention the tilt, answer no.',
    },
  ],

  fluxo: {
    colunas: 'equivoco',
    rotuloItem: 'Student answer',
    lote: 4,
    ritmo: 3800,
    humano: { limiar: 0.75, rotulo: 'Teacher reviews', icone: '🧑‍🏫' },
    cartao: { titulo: 'aluno', subtitulo: 'turma', texto: 'resposta', avatar: 'avatar' },
    entrada: { placeholder: 'Enter a student answer (for example: "the Sun is closer to us in summer")…', botao: 'Diagnose' },
    rotuloFila: 'Incoming answers',
    rotuloFeitos: 'answers',
  },
  textoItem: (it) => it.resposta,

  // The next exercise comes from our content, not from Jev.
  cartaoExtra(item, resp) {
    const ex = EXERCICIOS[resp.equivoco && resp.equivoco.choice];
    return ex ? `<span class="mj-chip info" title="${esc(ex.longo)}">${esc(ex.curto)}</span>` : '';
  },
  // Code calculates class statistics.
  aoDecidir(item, resp, extra) {
    const c = resp.equivoco && resp.equivoco.choice;
    if (!c) return;
    extra.total = (extra.total || 0) + 1;
    extra[c] = (extra[c] || 0) + 1;
  },
  resumoExtra(extra) {
    const total = extra.total || 0;
    if (!total) return [];
    const nomes = { distancia_do_sol: 'distance from the Sun', sol_mais_forte: 'stronger Sun', clima_nuvens: 'weather and clouds', outro: 'other / no cause' };
    const certos = extra.inclinacao_eixo || 0;
    const [pior, n] = Object.keys(nomes).map((k) => [k, extra[k] || 0]).sort((a, b) => b[1] - a[1])[0];
    return [
      { rotulo: 'correct answers', valor: `${certos} of ${total} (${Math.round((certos / total) * 100)}%)` },
      { rotulo: 'most common misconception', valor: n ? `${nomes[pior]} (${n})` : '—' },
    ];
  },

  dados: [
    { id: 'r1', aluno: 'Ana Beatriz', turma: '7º B', avatar: '👧', resposta: 'Porque a Terra é inclinada, aí em dezembro a parte de baixo dela (o sul) fica mais virada pro Sol.', esperado: { equivoco: 'inclinacao_eixo', mistura: false } },
    { id: 'r2', aluno: 'Lucas Mendes', turma: '7º B', avatar: '👦', resposta: 'Porque em dezembro a Terra tá mais perto do Sol, aí aqui fica mais quente.', esperado: { equivoco: 'distancia_do_sol', mistura: false } },
    { id: 'r3', aluno: 'Júlia Rocha', turma: '7º B', avatar: '👧', resposta: 'o sol é mais forte aqui no brasil e lá é mais fraco', esperado: { equivoco: 'sol_mais_forte', mistura: false } },
    { id: 'r4', aluno: 'Pedro Henrique', turma: '7º B', avatar: '🧒', resposta: 'Na Europa tem mais nuvem e neve, por isso lá é frio.', esperado: { equivoco: 'clima_nuvens', mistura: false } },
    { id: 'r5', aluno: 'Sofia Lima', turma: '7º B', avatar: '👩', resposta: 'Por causa do eixo da Terra, que é torto uns 23 graus. Os raios do Sol chegam mais retos aqui no fim do ano.', esperado: { equivoco: 'inclinacao_eixo', mistura: false } },
    { id: 'r6', aluno: 'Gabriel Souza', turma: '7º B', avatar: '👦', resposta: 'Porque quando é dia aqui é noite lá.', esperado: { equivoco: 'outro', mistura: false } },
    { id: 'r7', aluno: 'Isabela Costa', turma: '7º B', avatar: '👧', resposta: 'A órbita da Terra é oval, então tem época do ano que a Europa fica mais longe do Sol.', esperado: { equivoco: 'distancia_do_sol', mistura: false } },
    { id: 'r8', aluno: 'Matheus Alves', turma: '7º B', avatar: '🧑', resposta: 'Porque no fim do ano o Sol esquenta mais.', esperado: { equivoco: 'sol_mais_forte', mistura: false } },
    { id: 'r9', aluno: 'Laura Martins', turma: '7º B', avatar: '👩‍🦱', resposta: 'Por causa do mar e das florestas. O Brasil é um país tropical.', esperado: { equivoco: 'clima_nuvens', mistura: false } },
    { id: 'r10', aluno: 'Enzo Ribeiro', turma: '7º B', avatar: '😅', resposta: 'sei lá prof kkkk', esperado: { equivoco: 'outro', mistura: false } },
    { id: 'r11', aluno: 'Valentina Dias', turma: '7º B', avatar: '👧', resposta: 'A Terra é inclinada, então cada hemisfério recebe o Sol de frente numa época. E também porque em janeiro a Terra fica mais perto do Sol.', esperado: { equivoco: 'inclinacao_eixo', mistura: true } },
    { id: 'r12', aluno: 'Davi Oliveira', turma: '7º B', avatar: '👦', resposta: 'Porque a Europa fica mais longe do Sol do que o Brasil.', esperado: { equivoco: 'distancia_do_sol', mistura: false } },
    { id: 'r13', aluno: 'Helena Pereira', turma: '7º B', avatar: '👩', resposta: 'O Sol bate mais direto no hemisfério sul nessa época por causa da inclinação da Terra.', esperado: { equivoco: 'inclinacao_eixo', mistura: false } },
    { id: 'r14', aluno: 'Miguel Carvalho', turma: '7º B', avatar: '🧒', resposta: 'Porque o Sol gira em volta da Terra e fica mais tempo do nosso lado.', esperado: { equivoco: 'outro', mistura: false } },
    { id: 'r15', aluno: 'Alice Fernandes', turma: '7º B', avatar: '👧', resposta: 'É por causa das correntes de ar frio que vêm do Polo Norte e congelam a Europa.', esperado: { equivoco: 'clima_nuvens', mistura: false } },
    { id: 'r16', aluno: 'Arthur Gomes', turma: '7º B', avatar: '👦', resposta: 'No verão o Sol libera mais calor pra Terra.', esperado: { equivoco: 'sol_mais_forte', mistura: false } },
    { id: 'r17', aluno: 'Manuela Barros', turma: '7º B', avatar: '👩‍🦰', resposta: 'a terra fica tipo um pião torto, ai cada metade pega mais sol numa parte do ano', esperado: { equivoco: 'inclinacao_eixo', mistura: false } },
    { id: 'r18', aluno: 'Heitor Nunes', turma: '7º B', avatar: '🧑', resposta: 'pq a europa ta mais longe do sol kkk', esperado: { equivoco: 'distancia_do_sol', mistura: false } },
    { id: 'r19', aluno: 'Lorena Castro', turma: '7º B', avatar: '👧', resposta: 'Porque lá é em cima e aqui é embaixo.', esperado: { mistura: false } },
    { id: 'r20', aluno: 'Bernardo Teixeira', turma: '7º B', avatar: '👦', resposta: 'Porque a Europa fica perto do Polo Norte, que é gelado o ano todo.', esperado: { equivoco: 'clima_nuvens', mistura: false } },
    { id: 'r21', aluno: 'Cecília Moura', turma: '7º B', avatar: '👩', resposta: 'Por causa da posição da Terra em relação ao Sol, que muda durante o ano.', esperado: { mistura: false } },
    { id: 'r22', aluno: 'Theo Barbosa', turma: '7º B', avatar: '🧒', resposta: 'pq o eixo da terra e enclinado entao o sol bate diferente em cada metade dependendo do mes', esperado: { equivoco: 'inclinacao_eixo', mistura: false } },
  ],
};
