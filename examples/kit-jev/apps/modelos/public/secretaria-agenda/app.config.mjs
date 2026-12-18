// Calendar Secretary — reads each meeting invitation and decides whether to accept, suggest another time, delegate, request an agenda or decline.
// To adapt: replace the person's rules (editable on screen), existing calendar events and invitations; code calculates scheduling conflicts.
const AGENDA = [
  { dia: '2026-10-21', das: '15:00', ate: '16:00', oque: 'dentista' },
  { dia: '2026-10-22', das: '10:00', ate: '11:00', oque: 'apresentação da campanha de Natal para a Óticas Lume' },
  { dia: '2026-10-23', das: '14:00', ate: '18:00', oque: 'tarde reservada com o filho' },
  { dia: '2026-10-26', das: '09:00', ate: '12:00', oque: 'oficina de planejamento 2027 com os sócios' },
];
const DIAS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const min = (h) => { const [a, b] = h.split(':').map(Number); return a * 60 + b; };
const hora = (m) => `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}`;
const dur = (n) => (n >= 60 ? `${Math.floor(n / 60)}h${n % 60 ? String(n % 60).padStart(2, '0') : ''}` : `${n} min`);
const esc = (s) => String(s ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

// Code checks whether an invitation overlaps an existing event.
function choque(dia, das, duracao) {
  const i = min(das), f = i + duracao;
  return AGENDA.find((x) => x.dia === dia && i < min(x.ate) && min(x.das) < f) || null;
}
const convite = (c) => {
  const [, mes, dd] = c.dia.split('-');
  const ch = choque(c.dia, c.das, c.duracao);
  return {
    ...c,
    quando: `${DIAS[new Date(c.dia + 'T12:00:00').getDay()]} ${mes}/${dd} · ${hora(min(c.das))} · ${dur(c.duracao)}`,
    choque: ch ? `${ch.oque} (${hora(min(ch.das))}–${hora(min(ch.ate))})` : '',
    conflito: ch ? `yes — overlaps "${ch.oque}", ${hora(min(ch.das))}–${hora(min(ch.ate))}` : 'no',
  };
};

export default {
  id: 'secretaria-agenda',
  titulo: 'Calendar Secretary',
  emoji: '🗓️',
  categoria: 'atendimento',
  ordem: 14,
  resumo: 'It reads every meeting invite against your rules and decides: accept, propose another time, delegate, ask for an agenda or decline.',
  descricao: 'Code checks the calendar and detects scheduling conflicts; Jev reads the sender, agenda and written rules to choose what to do. Low-confidence invitations are left for you, and you can change the rules by editing text.',
  marcas: ['volume', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#9333ea', acento2: '#fbbf24' },

  contexto: {
    pessoa: 'Marina Torres, managing partner at Faro Digital, a 12-person marketing agency',
    hoje: 'Tuesday, 10/20/2026',
    regras: '- Accept: clients, prospects, partners and final interviews for senior roles when the invitation has an agenda and does not conflict with the calendar.\n- Agency publicity (podcasts, talks, press) is also important to me.\n- If it matters but conflicts with the calendar, suggest another time.\n- Delegate operational or routine meetings, or meetings with current vendors, when I am not the decision-maker, to Júlia, the project coordinator.\n- Decline unsolicited sales pitches, generic webinars and events that do not benefit the agency.\n- Before deciding, request an agenda for invitations without one (even from a client), from someone I do not know or that do not say what is expected of me.',
    agenda_ja_marcada: AGENDA.map((a) => `${a.dia} ${a.das}–${a.ate}: ${a.oque}`),
  },
  editavel: { campo: 'regras', rotulo: "Marina's rules (Jev reads this)", botao: 'Rules', ajuda: 'Try changing the delegation rule to "I do not delegate; I will attend myself" or say you accept client meetings without an agenda, then press ▶ again.' },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', titulo: 'Decision',
      pergunta: 'What should Marina do with this invitation? Follow contexto.regras to decide whether to accept, delegate, request an agenda or decline. If the invitation matters but "Calendar conflict" says "yes", suggest another time.',
      opcoes: [
        { id: 'aceitar', rotulo: 'Accept', icone: '✅', cor: '#22c55e', desc: 'attend the meeting: the rules say to accept this kind of invitation and there is NO calendar conflict' },
        { id: 'propor_outro_horario', rotulo: 'Suggest another time', icone: '🔁', cor: '#f59e0b', desc: 'the meeting matters to Marina, but it DOES conflict with the calendar: suggest another day or time' },
        { id: 'delegar', rotulo: 'Delegate to Júlia', icone: '👥', cor: '#60a5fa', desc: 'send Júlia in her place when the rules say Marina does not need to attend (for example, a routine or operational meeting)' },
        { id: 'perguntar', rotulo: 'Request an agenda', icone: '❓', cor: '#a78bfa', desc: 'reply asking for an agenda before deciding, when the rules require it (for example, a vague invitation or one from a stranger)' },
        { id: 'recusar', rotulo: 'Decline', icone: '🚫', cor: '#f87171', desc: 'say no when the rules require declining (for example, an unsolicited sales pitch or generic webinar)' },
      ],
    },
    {
      id: 'preparar', tipo: 'noul', titulo: 'Prepare materials', rotulo: 'prepare materials', icone: '📎', tom: 'acento', limiar: 0.6,
      pergunta: 'If Marina attends this meeting, does she need to bring prepared materials (numbers, a presentation, a proposal or creative work to approve)?',
    },
  ],

  fluxo: {
    colunas: 'acao',
    rotuloItem: 'Invitation',
    rotuloFila: 'Incoming invitations',
    lote: 4,
    ritmo: 5500,
    humano: { limiar: 0.8, rotulo: 'Marina decides', icone: '🙋‍♀️' },
    cartao: { titulo: 'assunto', subtitulo: 'de', texto: 'descricao', meta: 'quando', avatar: 'avatar' },
    entrada: { placeholder: 'Paste an invitation (who, subject, when, agenda) to see what the secretary would do…', botao: 'Decide' },
    rotuloFeitos: 'invitations',
  },
  // Jev receives the full invitation plus the conflict calculated by code.
  textoItem: (c) => `From: ${c.de}\nSubject: ${c.assunto}\nWhen: ${c.quando}\nAgenda: ${c.descricao || '(no description)'}\nCalendar conflict: ${c.conflito}`,
  cartaoExtra(item) {
    return item.choque ? `<span class="mj-chip ruim" title="calculated by comparing against the calendar">⚠ conflicts with: ${esc(item.choque)}</span>` : '';
  },

  dados: [
    convite({ id: 'c1', de: 'Rafael (Óticas Lume — cliente)', avatar: '👓', assunto: 'Aprovação final das peças de Natal', dia: '2026-10-22', das: '11:00', duracao: 60, descricao: 'Logo depois da apresentação: aprovar as peças finais com a diretoria da Lume para a campanha ir ao ar dia 1º.', esperado: { acao: 'aceitar', preparar: true } }),
    convite({ id: 'c2', de: 'Carlos Braga (Construtora Base Forte — cliente)', avatar: '🏗️', assunto: 'Kickoff do site novo', dia: '2026-10-22', das: '10:30', duracao: 90, descricao: 'Alinhar escopo, cronograma e acessos do site novo da construtora com a equipe de vocês.', esperado: { acao: 'propor_outro_horario' } }),
    convite({ id: 'c3', de: 'Equipe de mídia', avatar: '📊', assunto: 'Daily do time de mídia', dia: '2026-10-21', das: '09:15', duracao: 15, descricao: 'Acompanhamento diário das campanhas no ar: o que subiu, o que pausou, o que precisa de verba.', esperado: { acao: 'delegar', preparar: false } }),
    convite({ id: 'c4', de: 'AdsMax (plataforma de anúncios)', avatar: '📣', assunto: 'Webinar: 7 segredos do tráfego pago em 2027', dia: '2026-10-27', das: '19:00', duracao: 60, descricao: 'Aula gratuita com especialistas. Garanta a sua vaga!', esperado: { acao: 'recusar', preparar: false } }),
    convite({ id: 'c5', de: 'Rodrigo Alves', avatar: '👤', assunto: 'Bate-papo rápido', dia: '2026-10-21', das: '11:00', duracao: 30, descricao: '', esperado: { acao: 'perguntar' } }),
    convite({ id: 'c6', de: 'Paulo Faro (sócio)', avatar: '🤝', assunto: 'Reunião de sócios — orçamento de 2027', dia: '2026-10-21', das: '15:00', duracao: 60, descricao: 'Fechar a previsão de receita e as contratações do ano que vem.', esperado: { acao: 'propor_outro_horario', preparar: true } }),
    convite({ id: 'c7', de: 'RH — Camila', avatar: '🧑‍💼', assunto: 'Entrevista final: designer sênior', dia: '2026-10-27', das: '14:00', duracao: 45, descricao: 'Última etapa com a candidata finalista para a vaga de designer sênior.', esperado: { acao: 'aceitar' } }),
    convite({ id: 'c8', de: 'Gráfica Ponto Alto (fornecedor atual)', avatar: '🖨️', assunto: 'Apresentação da tabela 2027', dia: '2026-10-28', das: '10:00', duracao: 30, descricao: 'Mostrar os novos preços de impressão e os prazos para o ano que vem.', esperado: { acao: 'delegar' } }),
    convite({ id: 'c9', de: 'Pedro Sales (Rede de Academias Pulso)', avatar: '🏋️', assunto: 'Diagnóstico de marketing para a rede', dia: '2026-10-28', das: '16:00', duracao: 60, descricao: 'Somos 14 academias e queremos entender como a agência pode cuidar do nosso Instagram e dos anúncios.', esperado: { acao: 'aceitar' } }),
    convite({ id: 'c10', de: 'VendaMais CRM', avatar: '📞', assunto: 'Demonstração do CRM VendaMais', dia: '2026-10-22', das: '15:00', duracao: 30, descricao: 'Uma demonstração rápida para mostrar como o nosso CRM pode ajudar a sua agência.', esperado: { acao: 'recusar', preparar: false } }),
    convite({ id: 'c11', de: 'Carlos Braga (Construtora Base Forte — cliente)', avatar: '🏗️', assunto: 'Alinhamento', dia: '2026-10-29', das: '10:00', duracao: 60, descricao: '', esperado: { acao: 'perguntar' } }),
    convite({ id: 'c12', de: 'Leo (atendimento)', avatar: '🗂️', assunto: 'Status semanal da conta Base Forte', dia: '2026-10-23', das: '09:00', duracao: 30, descricao: 'Revisar as entregas da semana e os próximos passos da conta.', esperado: { acao: 'delegar' } }),
    convite({ id: 'c13', de: 'Podcast Empreender Hoje', avatar: '🎙️', assunto: 'Entrevista sobre a agência', dia: '2026-10-23', das: '15:00', duracao: 60, descricao: 'Conversa de 40 minutos sobre como a Faro Digital cresceu e o que vem por aí. Gravação remota.', esperado: { acao: 'propor_outro_horario' } }),
    convite({ id: 'c14', de: 'Mariana Costa', avatar: '👩', assunto: 'Proposta de parceria', dia: '2026-10-27', das: '11:00', duracao: 45, descricao: 'Oi, Marina! Tenho uma proposta que pode interessar à Faro. Podemos conversar?', esperado: { acao: 'perguntar' } }),
    convite({ id: 'c15', de: 'Equipe de criação', avatar: '🎨', assunto: 'Escolha da paleta do catálogo da Lume', dia: '2026-10-26', das: '15:00', duracao: 30, descricao: 'Escolher entre as 3 paletas de cor do catálogo impresso.', esperado: { acao: 'delegar' } }),
    convite({ id: 'c16', de: 'Associação Comercial do Bairro', avatar: '☕', assunto: 'Café de networking com empresários', dia: '2026-10-29', das: '08:00', duracao: 90, descricao: 'Café da manhã mensal com 40 empresários da região. Traga seus cartões!' }),
    convite({ id: 'c17', de: 'Estúdio Lente Viva', avatar: '📷', assunto: 'Conheça o nosso estúdio', dia: '2026-10-30', das: '10:00', duracao: 60, descricao: 'Somos um estúdio de fotografia novo e queremos apresentar o nosso portfólio para a agência.', esperado: { acao: 'recusar' } }),
    convite({ id: 'c18', de: 'Fernanda (Óticas Lume — cliente)', avatar: '👓', assunto: 'Resultado da campanha de Dia dos Pais', dia: '2026-10-26', das: '10:00', duracao: 60, descricao: 'Apresentar os números da campanha e discutir a verba do próximo trimestre.', esperado: { acao: 'propor_outro_horario' } }),
    convite({ id: 'c19', de: 'Luiza Tanaka (Café Aroma — cliente)', avatar: '☕', assunto: 'Briefing da nova embalagem', dia: '2026-10-29', das: '14:00', duracao: 60, descricao: 'Passar o briefing da linha de cafés especiais que lança em março.', esperado: { acao: 'aceitar' } }),
    convite({ id: 'c20', de: 'Leo (atendimento)', avatar: '🗂️', assunto: 'Revisar legendas da Base Forte', dia: '2026-10-27', das: '16:30', duracao: 20, descricao: 'Revisar duas legendas com a equipe antes de publicar.', esperado: { acao: 'delegar' } }),
  ],
};
