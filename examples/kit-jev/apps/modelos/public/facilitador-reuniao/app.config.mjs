// Meeting Facilitator — Jev labels each statement (decision, task, open question, off-topic…) and asks for task owners.
// To adapt: replace the agenda and participants in the context; meeting notes and scorecard copy are in responder.
const TIPOS = [
  { id: 'decisao', rotulo: 'Decision', icone: '✅', tom: 'bom', desc: 'the group settles an agenda item ("then it is decided…", "done: we will use option B")' },
  { id: 'tarefa', rotulo: 'Task', icone: '📌', tom: 'acento', desc: 'something someone needs to DO after the meeting, with or without an owner ("I will call the clients," "someone needs to update the FAQ")' },
  { id: 'pergunta_sem_resposta', rotulo: 'Open question', icone: '❓', tom: 'medio', desc: 'an agenda-related question that has not been answered in the meeting' },
  { id: 'fuga_da_pauta', rotulo: 'Off-topic', icone: '↪️', tom: 'ruim', desc: 'a subject unrelated to the agenda, such as sports, a party, gossip, or another project' },
  { id: 'informacao', rotulo: 'Information', icone: 'ℹ️', tom: 'info', desc: 'agenda-related status, data, or context, or the introduction of an agenda item' },
  { id: 'outro', rotulo: 'Other', icone: '💬', tom: '', desc: 'a greeting, standalone agreement, or statement without useful content' },
];
const ATA = { decisao: 0, tarefa: 0, sem_dono: 0, pergunta_sem_resposta: 0, fuga_da_pauta: 0 };
const sistema = (texto) => ({ texto, quem: '__sistema', classe: 'sistema' });
const conta = (n, um, varios) => `${n} ${n === 1 ? um : varios}`;
const temDono = (resp) => !!(resp.tem_responsavel && resp.tem_responsavel.noul >= 0.5);

export default {
  id: 'facilitador-reuniao',
  titulo: 'Meeting Facilitator',
  emoji: '🧭',
  categoria: 'voz',
  ordem: 64,
  resumo: 'It listens to the meeting, writes down decisions and tasks as they happen, asks for an owner and pulls the group back when the talk drifts off the agenda.',
  descricao: 'Jev classifies each statement from a closed list and checks whether tasks have owners. Meeting notes build themselves as the conversation happens: decisions are recorded, unassigned tasks get an immediate follow-up, and off-topic comments are redirected to the agenda.',
  marcas: ['imediato', 'volume', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#84cc16', acento2: '#22d3ee' },

  contexto: {
    empresa: 'Lumen Apps (fictional), an ordering app for restaurants',
    pauta: 'Version 2.0 launch: date, campaign, clients who reported billing issues, and annual plan pricing',
    participantes: 'Ana (product, facilitator), Bruno (development), Carla (marketing), Diego (sales)',
  },

  decisoes: [
    {
      id: 'tipo_fala', tipo: 'choice', papel: 'destaque', titulo: 'Statement type',
      pergunta: 'What type of statement is this for the meeting notes? The agenda is in contexto.pauta. A task is something to DO after the meeting, even if it has no owner; a decision is a choice settled by the group; an open question concerns the agenda and is still unanswered; off-topic means unrelated to the agenda, even if introduced with "speaking of which."',
      opcoes: TIPOS,
    },
    {
      id: 'tem_responsavel', tipo: 'noul', papel: 'contador', titulo: 'Tasks with an owner', rotuloSim: 'assigned', rotuloNao: 'unassigned', tom: 'bom', limiar: 0.5,
      pergunta: 'Does the current statement include a task AND say WHO will do it? YES when someone commits ("I will call," "leave it to me") or names a person ("Carla will handle it"). NO when it says "someone," "we," or "we need to" without naming an owner, and NO when there is no task (information, question, decision without a task, or off-topic statement).',
    },
  ],

  conversa: {
    skin: 'reuniao',
    titulo: 'Lumen Apps · weekly meeting',
    subtitulo: 'agenda: Version 2.0 launch',
    avatar: '🧭',
    abertura: '🧭 Facilitator on: Jev listens to each statement and builds the meeting notes live',
    participantes: {
      ana: { nome: 'Ana · product', avatar: '👩🏽‍💼', lado: 'esq' },
      bruno: { nome: 'Bruno · development', avatar: '👨🏻‍💻', lado: 'esq' },
      carla: { nome: 'Carla · marketing', avatar: '👩🏼‍🎨', lado: 'esq' },
      diego: { nome: 'Diego · sales', avatar: '🧔🏾', lado: 'esq' },
    },
    analisar: ['ana', 'bruno', 'carla', 'diego'],
    voce: 'ana',
    escolherQuem: true,
    placeholder: 'Speak as someone in the meeting (e.g., "someone needs to review the contract")',
    tituloPlacar: 'Meeting scorecard',
    selo(resp) {
      const t = TIPOS.find((x) => x.id === (resp.tipo_fala && resp.tipo_fala.choice));
      if (!t || t.id === 'outro') return null;
      if (t.id === 'tarefa') return temDono(resp) ? { texto: 'assigned task', tom: 'bom', icone: '📌' } : { texto: 'unassigned task', tom: 'ruim', icone: '⚠️' };
      return { texto: t.rotulo, tom: t.tom || 'acento', icone: t.icone };
    },
    responder(resp, fala, ctx, estado) {
      const t = resp.tipo_fala && resp.tipo_fala.choice;
      const n = (estado.ata ||= { ...ATA });
      if (t === 'tarefa' && !temDono(resp)) n.sem_dono++;
      if (t in n) n[t]++;
      const placar = `Notes: ${conta(n.decisao, 'decision', 'decisions')} · ${conta(n.tarefa, 'task', 'tasks')} (${n.sem_dono} unassigned) · ${conta(n.pergunta_sem_resposta, 'open question', 'open questions')} · ${conta(n.fuga_da_pauta, 'off-topic comment', 'off-topic comments')}`;
      if (t === 'fuga_da_pauta') return sistema(`↪️ Off topic. Returning to: ${ctx.pauta.split(':')[0]}. (${placar})`);
      if (t === 'decisao') return sistema(`📝 Decision #${n.decisao} added to the notes. (${placar})`);
      if (t === 'tarefa' && !temDono(resp)) return sistema(`⚠️ Unassigned task: who will take it? (${placar})`);
      if (t === 'tarefa') return sistema(`📝 Task #${n.tarefa} added to the notes with an owner. (${placar})`);
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Launch date',
      falas: [
        { quem: 'ana', texto: 'Bom dia, gente! Pauta de hoje: a data de lançamento da versão 2.0.', esperado: { tipo_fala: ['informacao', 'outro'], tem_responsavel: false } },
        { quem: 'bruno', texto: 'Do meu lado, o pagamento por Pix já está pronto e testado.', esperado: { tipo_fala: 'informacao', tem_responsavel: false } },
        { quem: 'carla', texto: 'E a campanha? Vai ter verba pra mídia paga ou não?', esperado: { tipo_fala: 'pergunta_sem_resposta', tem_responsavel: false } },
        { quem: 'diego', texto: 'Falando nisso, vocês viram o jogo ontem? Que virada!', esperado: { tipo_fala: 'fuga_da_pauta', tem_responsavel: false } },
        { quem: 'ana', texto: 'Voltando: fica decidido que o lançamento é dia 12 de novembro.', esperado: { tipo_fala: 'decisao', tem_responsavel: false } },
        { quem: 'bruno', texto: 'Fechado. Eu publico nas lojas de aplicativo até o dia 10.', esperado: { tipo_fala: 'tarefa', tem_responsavel: true } },
      ],
    },
    {
      titulo: 'Unassigned tasks',
      falas: [
        { quem: 'ana', texto: 'Agora, os clientes que reclamaram do boleto na versão antiga.', esperado: { tipo_fala: ['informacao', 'outro'] } },
        { quem: 'diego', texto: 'Eu ligo hoje mesmo pros três maiores.', esperado: { tipo_fala: 'tarefa', tem_responsavel: true } },
        { quem: 'carla', texto: 'Alguém precisa atualizar o FAQ do site antes do lançamento.', esperado: { tipo_fala: 'tarefa', tem_responsavel: false } },
        { quem: 'bruno', texto: 'E o aviso dentro do app? Quem escreve o texto?', esperado: { tipo_fala: ['pergunta_sem_resposta', 'tarefa'], tem_responsavel: false } },
        { quem: 'carla', texto: 'Deixa comigo, eu escrevo até quinta.', esperado: { tipo_fala: 'tarefa', tem_responsavel: true } },
        { quem: 'diego', texto: 'Mudando de assunto: a festa de fim de ano vai ser onde?', esperado: { tipo_fala: 'fuga_da_pauta', tem_responsavel: false } },
      ],
    },
    {
      titulo: 'Annual plan pricing',
      falas: [
        { quem: 'ana', texto: 'Último ponto: o preço do plano anual.', esperado: { tipo_fala: ['informacao', 'outro'] } },
        { quem: 'diego', texto: 'Os clientes grandes estão pedindo plano anual com desconto.', esperado: { tipo_fala: 'informacao', tem_responsavel: false } },
        { quem: 'carla', texto: 'Quanto de desconto dá pra dar sem perder margem?', esperado: { tipo_fala: 'pergunta_sem_resposta', tem_responsavel: false } },
        { quem: 'ana', texto: 'Então fica decidido: plano anual com 15% de desconto.', esperado: { tipo_fala: 'decisao', tem_responsavel: false } },
        { quem: 'diego', texto: 'Beleza. Eu aviso os clientes grandes amanhã cedo.', esperado: { tipo_fala: 'tarefa', tem_responsavel: true } },
      ],
    },
  ],
};
