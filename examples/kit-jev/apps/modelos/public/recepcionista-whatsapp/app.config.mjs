// WhatsApp Receptionist — understands the patient's request and selects only genuinely available appointment slots.
// To adapt: change the clinic, available slots (ideally from its calendar), and prepared replies.
const HORARIOS = [
  { id: 'qua_0900', rotulo: 'Wednesday (Oct 21) at 9:00 am' },
  { id: 'qua_1330', rotulo: 'Wednesday (Oct 21) at 1:30 pm' },
  { id: 'qua_1500', rotulo: 'Wednesday (Oct 21) at 3:00 pm' },
  { id: 'qua_1700', rotulo: 'Wednesday (Oct 21) at 5:00 pm' },
  { id: 'qui_1000', rotulo: 'Thursday (Oct 22) at 10:00 am' },
  { id: 'qui_1430', rotulo: 'Thursday (Oct 22) at 2:30 pm' },
  { id: 'sex_0830', rotulo: 'Friday (Oct 23) at 8:30 am' },
  { id: 'sex_1600', rotulo: 'Friday (Oct 23) at 4:00 pm' },
];

export default {
  id: 'recepcionista-whatsapp',
  titulo: 'WhatsApp Receptionist',
  emoji: '🦷',
  categoria: 'atendimento',
  ordem: 9,
  resumo: 'It understands "I can do tomorrow after lunch, but I leave before 4" and only books a slot that is really free.',
  descricao: 'For each message, Jev identifies the patient’s intent, picks ONE genuinely available appointment slot (or “none works” or “ask”), and detects urgency. Replies use clinic-approved templates: no invented appointment times or promises.',
  marcas: ['immediate', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#25d366', acento2: '#34b7f1' },

  contexto: {
    clinica: 'Clínica Sorriso Pleno — dentistry in Belo Horizonte, Dr. Helena Duarte',
    hoje: 'Tuesday, Oct 20, 2026, 2 pm',
    horarios_livres: HORARIOS.map((h) => h.rotulo),
    precos: 'consultation R$ 120 (credited toward treatment); cleaning R$ 180',
    convenios: 'Odontoprev, Amil Dental, and SulAmérica Odonto',
  },

  decisoes: [
    {
      id: 'intencao', tipo: 'choice', papel: 'destaque', titulo: 'Intent',
      pergunta: 'What does the patient want in their latest message, considering the conversation so far?',
      opcoes: [
        { id: 'agendar', rotulo: 'Book', icone: '📅', desc: 'wants to book an appointment or is choosing a date and time' },
        { id: 'remarcar', rotulo: 'Reschedule', icone: '🔁', desc: 'wants to change an existing appointment' },
        { id: 'cancelar', rotulo: 'Cancel', icone: '❌', desc: 'wants to cancel without rescheduling' },
        { id: 'confirmar', rotulo: 'Confirm', icone: '👍', desc: 'accepts or confirms a time offered by the clinic' },
        { id: 'preco', rotulo: 'Price', icone: '💰', desc: 'asks how much an appointment or treatment costs' },
        { id: 'convenio', rotulo: 'Insurance', icone: '🪪', desc: 'asks whether the clinic accepts their insurance plan' },
        { id: 'duvida', rotulo: 'Clinical question', icone: '❓', desc: 'asks about treatment, pain, or care' },
        { id: 'outro', rotulo: 'Other', icone: '💬', desc: 'a greeting, thank-you, or another topic' },
      ],
    },
    {
      id: 'horario', tipo: 'choice', titulo: 'Available appointment',
      pergunta: 'If the patient said when they are available, which open appointment slot fits? Choose “none” if no open slot works, or “ask” if they did not say when they are available or were too vague.',
      opcoes: () => [
        ...HORARIOS.map((h) => ({ id: h.id, rotulo: h.rotulo, desc: h.rotulo })),
        { id: 'nenhum', rotulo: 'None works', desc: 'the patient asked for a time with no available appointment' },
        { id: 'perguntar', rotulo: 'Ask', desc: 'the patient did not say when they are available or was too vague' },
      ],
    },
    {
      id: 'urgente', tipo: 'noul', papel: 'checklist', titulo: 'Urgency', rotulo: 'urgent', rotuloSim: 'needs care today', rotuloNao: 'not urgent', alerta: true, limiar: 0.5,
      pergunta: 'Does the patient report severe pain, bleeding, swelling, a broken tooth, or fever — anything that needs care today?',
    },
  ],

  conversa: {
    skin: 'whatsapp',
    titulo: 'Clínica Sorriso Pleno',
    subtitulo: 'online · automated service by Jev',
    avatar: '🦷',
    participantes: {
      paciente: { nome: 'Patient', avatar: '🙂', lado: 'esq' },
      bot: { nome: 'Clínica Sorriso Pleno', avatar: '🦷', lado: 'dir' },
    },
    analisar: ['paciente'],
    voce: 'paciente',
    placeholder: 'Write as the patient (e.g. “Could I come Friday morning?”)',
    responder(resp, fala, ctx, estado) {
      const intencao = resp.intencao && resp.intencao.choice;
      const h = resp.horario && resp.horario.choice;
      if (resp.urgente && resp.urgente.noul >= 0.5) return { texto: 'I’m sorry! 🙏 I’ll connect you with our team now so they can fit you in today. One moment, please.', marca: 'urgent → team' };
      const slot = HORARIOS.find((x) => x.id === h);
      if (['agendar', 'remarcar'].includes(intencao)) {
        if (slot) { estado.ofertado = slot.rotulo; return { texto: `Great! I have ${slot.rotulo} with Dr. Helena. Shall I confirm it for you? ✅`, marca: 'actual calendar slot' }; }
        if (h === 'nenhum') return 'That time is already fully booked 😕 The nearest openings are Wednesday at 5:00 pm or Thursday at 10:00 am. Would either work?';
        return 'Of course! Which day and part of the day work best for you: morning, afternoon, or late afternoon?';
      }
      if (intencao === 'confirmar') return estado.ofertado ? `Confirmed: ${estado.ofertado}. You’ll get a reminder the day before. See you then! 😊` : 'Sounds good! Which time would you like to confirm?';
      if (intencao === 'cancelar') return 'No problem, I canceled your appointment. Message us here whenever you would like to reschedule. 💙';
      if (intencao === 'preco') return `Our prices: ${ctx.precos}. Would you like to book a consultation?`;
      if (intencao === 'convenio') return `We accept ${ctx.convenios}. Which plan do you have?`;
      if (intencao === 'duvida') return 'Good question! I’ll ask Dr. Helena to reply here later today. 👩‍⚕️';
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Book a cleaning',
      falas: [
        { quem: 'paciente', texto: 'oi, boa tarde! queria marcar uma limpeza' },
        { quem: 'paciente', texto: 'consigo amanhã depois do almoço, mas tenho que sair antes das 4' },
        { quem: 'paciente', texto: 'pode ser, fechado!' },
      ],
    },
    {
      titulo: 'Reschedule',
      falas: [
        { quem: 'paciente', texto: 'Oi, tenho consulta quinta de manhã mas surgiu uma viagem, dá pra trocar?' },
        { quem: 'paciente', texto: 'amanhã no fim da tarde, depois do trabalho, tipo 6 e meia' },
        { quem: 'paciente', texto: 'ah então quarta às 5 serve sim' },
        { quem: 'paciente', texto: 'confirmado, obrigada!' },
      ],
    },
    {
      titulo: 'Urgency',
      falas: [
        { quem: 'paciente', texto: 'bom dia, vocês atendem amil dental?' },
        { quem: 'paciente', texto: 'é que meu dente quebrou ontem à noite comendo e tá doendo muito, o rosto até inchou' },
      ],
    },
  ],
};
