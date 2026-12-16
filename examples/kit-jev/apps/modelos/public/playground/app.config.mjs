// Jev Playground — build a state and questions without code, inspect probabilities, and copy ready-to-use code.
// To adapt: add presets for your business scenarios.
export default {
  id: 'playground',
  titulo: 'Jev Playground',
  emoji: '🛝',
  categoria: 'construtores',
  ordem: 46,
  resumo: 'Build questions without code, see the Jev probabilities and take away ready-made code (curl, JavaScript, Python).',
  descricao: 'Jev receives a state (your data) and typed questions: choice (select an option), score (rate on a scale), and noul (yes or no). Build these on screen, try them, and copy the code into your project. This is the starting point for all the other apps.',
  marcas: ['instant'],
  motor: 'laboratorio',
  tema: { acento: '#f59e0b', acento2: '#ef4444' },
  decisoes: [],

  laboratorio: {
    pausa: 3400,
    presets: [
      {
        titulo: 'Message triage',
        state: { canal: 'WhatsApp de uma escola de inglês', mensagem: 'Oi! Minha filha tem 12 anos, vocês têm turma à tarde? Quanto custa?' },
        questions: {
          intencao: { type: 'choice', instructions: 'What is the intent of this message?', criteria: { matricula: 'wants to enroll or ask about prices and schedules', suporte: 'already a student and needs help', financeiro: 'bill or payment', outro: 'another topic' } },
          urgencia: { type: 'score', instructions: 'How quickly should the school respond?', criteria: ['can wait', 'today', 'now'] },
          lead_quente: { type: 'noul', instructions: 'Is this a promising lead likely to enroll?' },
        },
      },
      {
        titulo: 'B2B lead score',
        state: { empresa: 'Transportadora com 140 caminhões', mensagem: 'Queremos automatizar o atendimento aos motoristas e o rastreio. Temos verba aprovada para este trimestre e preciso de uma proposta até sexta.' },
        questions: {
          orcamento: { type: 'noul', instructions: 'Does the message indicate an approved budget?' },
          prazo: { type: 'score', instructions: 'How urgent is the purchase?', criteria: ['no deadline', 'this year', 'this quarter', 'this week'] },
          proximo_passo: { type: 'choice', instructions: 'What is the best next sales step?', criteria: { reuniao: 'schedule a meeting with sales', proposta: 'send a proposal directly', material: 'send educational material', descartar: 'not a customer' } },
        },
      },
      {
        titulo: 'Comment moderation',
        state: 'Comentário num vídeo: "kkkk esse cara não sabe nada, volta pra escola, palhaço"',
        questions: {
          acao: { type: 'choice', instructions: 'What should we do with this comment?', criteria: { publicar: 'normal; safe to publish', ocultar: 'offensive or a personal attack', revisar: 'uncertain; a person should decide' } },
          toxicidade: { type: 'score', instructions: 'How toxic is this comment?', criteria: ['not at all', 'mild', 'offensive', 'very offensive'] },
        },
      },
    ],
  },
};
