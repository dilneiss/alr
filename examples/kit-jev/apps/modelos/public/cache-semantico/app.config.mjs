// Semantic Cache — every incoming question is compared with the answers already stored: if one fits completely, it leaves the cache right away.
// To adapt: replace contexto.cache with the questions and answers from your support (the lanes come from it) and the sample questions.
const LIMIAR = 0.8; // below this confidence the question does not use the cache: it goes to the LLM
const ICONES = ['↩️', '✖️', '🎓', '🧾', '⏳', '📱', '💾', '💾', '💾', '💾'];
const CORES = ['#f472b6', '#f87171', '#a78bfa', '#fb923c', '#60a5fa', '#34d399', '#e879f9', '#facc15', '#2dd4bf', '#94a3b8'];

// answer served from the cache? (same rule as the lanes: it chose a stored one with high confidence)
function doCache(resp) {
  const a = resp && resp.mesma;
  if (!a || !a.probabilities || a.choice === 'nova') return false;
  return Math.max(...Object.values(a.probabilities)) >= LIMIAR;
}

export default {
  id: 'cache-semantico',
  titulo: 'Semantic Cache',
  emoji: '💾',
  categoria: 'construtores',
  ordem: 51,
  resumo: 'Every incoming question is compared with the ones already answered: if a stored answer fits as it is, it goes out right away without calling the LLM.',
  descricao: 'Embeddings find "similar" questions, and that is where a cache goes wrong: "deadline to request a refund" and "how long does the refund take" are neighbors and need different answers. Jev decides whether the stored answer answers the new question completely; when in doubt, the question goes to the LLM.',
  marcas: ['instant', 'threshold'],
  motor: 'fluxo',
  tema: { acento: '#2c7a8c', acento2: '#7fd1b9' },
  origem: 'our probe: 6 of 6 pairs correct (paraphrases and traps)',
  tarefa: 'decide whether an answer already stored in the cache answers the new question completely, without changing anything',

  contexto: {
    atendimento: 'chat on the Escola Trilha Criativa website, online design and photography courses',
    cache: [
      { id: 'reembolso', curto: 'Refund deadline', pergunta: 'Qual o prazo para pedir reembolso?', resposta: 'Você pode pedir o reembolso em até 7 dias corridos depois da compra, em Minha conta › Pedidos.' },
      { id: 'cancelar', curto: 'Cancel subscription', pergunta: 'Como cancelo minha assinatura?', resposta: 'Em Minha conta › Assinatura › Cancelar. O acesso continua até o fim do período já pago.' },
      { id: 'certificado', curto: 'Is there a certificate?', pergunta: 'O curso tem certificado?', resposta: 'Sim. O certificado digital sai automaticamente quando você conclui 100% das aulas.' },
      { id: 'boleto', curto: 'Pay by bank slip', pergunta: 'Posso pagar no boleto?', resposta: 'Sim, à vista no boleto. O acesso é liberado em até 2 dias úteis depois do pagamento.' },
      { id: 'acesso', curto: 'Access duration', pergunta: 'Por quanto tempo tenho acesso às aulas?', resposta: 'Você tem 12 meses de acesso a todas as aulas, contados da data da compra.' },
      { id: 'celular', curto: 'Watch on mobile', pergunta: 'Dá para assistir às aulas pelo celular?', resposta: 'Sim, pelo navegador do celular ou pelo nosso app, com a mesma conta.' },
    ],
  },

  decisoes: [
    {
      id: 'mesma', tipo: 'choice', titulo: 'Resposta guardada',
      pergunta: 'Can this new question use a response ALREADY STORED in the cache, without changing anything? Choose a stored question only if the stored answer answers the new question completely. If the new question asks for something else (another deadline, another payment method, another detail, another situation), choose "new".',
      // as raias saem do contexto: uma por pergunta guardada + "nova"
      opcoes: (ctx) => [
        ...ctx.cache.map((c, i) => ({ id: c.id, rotulo: c.curto, icone: ICONES[i] || '💾', cor: CORES[i] || '#94a3b8', desc: `stored question: "${c.pergunta}" — stored answer: "${c.resposta}"` })),
        { id: 'nova', rotulo: 'New → LLM', icone: '✨', cor: '#22d3ee', desc: 'no stored answer fits completely: the question asks for other information, another case or another detail, and goes to the LLM' },
      ],
    },
  ],

  fluxo: {
    colunas: 'mesma',
    rotuloItem: 'New question',
    rotuloFila: 'Questions arriving',
    lote: 2,
    ritmo: 2600,
    humano: { limiar: LIMIAR, rotulo: 'In doubt → LLM', icone: '🤔' },
    cartao: { titulo: 'pergunta', subtitulo: 'quem', meta: 'hora', avatar: 'avatar' },
    entrada: { placeholder: 'Write a student question (e.g. "does the certificate list class hours?") and see whether it comes from the cache…', botao: 'Ask' },
    rotuloFeitos: 'questions',
  },
  textoItem: (item) => item.pergunta,

  cartaoExtra(item, resp) {
    const a = resp && resp.mesma;
    if (!a) return '';
    if (doCache(resp)) return '<span class="mj-chip bom">💾 served from the cache</span>';
    if (a.choice === 'nova') return '<span class="mj-chip info">✨ the LLM answers</span>';
    return '<span class="mj-chip medio">🤔 the LLM double-checks</span>';
  },

  aoDecidir(item, resp, extra) {
    extra.total = (extra.total || 0) + 1;
    if (doCache(resp)) extra.cache = (extra.cache || 0) + 1;
  },

  resumoExtra(extra) {
    if (!extra.total) return [];
    const c = extra.cache || 0;
    return [
      { rotulo: 'served from the cache', valor: `${Math.round((c / extra.total) * 100)}% (${c} of ${extra.total})` },
      { rotulo: 'LLM calls avoided', valor: String(c) },
    ];
  },

  // in pairs: the paraphrase and the trap of the same subject arrive together
  dados: [
    { id: 'q1', pergunta: 'até quando eu posso pedir meu dinheiro de volta?', quem: 'Carla', hora: '09:02', avatar: '👩', esperado: { mesma: 'reembolso' } },
    { id: 'q2', pergunta: 'quanto tempo demora pra cair o reembolso no cartão?', quem: 'Rafael', hora: '09:04', avatar: '🧔', esperado: { mesma: 'nova' } },
    { id: 'q3', pergunta: 'quero cancelar o plano, como faz?', quem: 'Juliana', hora: '09:07', avatar: '👩‍🦱', esperado: { mesma: 'cancelar' } },
    { id: 'q4', pergunta: 'se eu cancelar, perco o certificado dos cursos que já terminei?', quem: 'Marcos', hora: '09:09', avatar: '👨', esperado: { mesma: 'nova' } },
    { id: 'q5', pergunta: 'dá certificado no final?', quem: 'Patrícia', hora: '09:12', avatar: '👩‍🦰', esperado: { mesma: 'certificado' } },
    { id: 'q6', pergunta: 'o certificado é reconhecido pelo MEC?', quem: 'Diego', hora: '09:15', avatar: '🧑', esperado: { mesma: 'nova' } },
    { id: 'q7', pergunta: 'aceita boleto bancário?', quem: 'Sônia', hora: '09:18', avatar: '👵', esperado: { mesma: 'boleto' } },
    { id: 'q8', pergunta: 'posso parcelar no boleto?', quem: 'Thiago', hora: '09:20', avatar: '🧑‍🦱', esperado: { mesma: 'nova' } },
    { id: 'q9', pergunta: 'o acesso às aulas expira?', quem: 'Larissa', hora: '09:23', avatar: '👩‍🎓', esperado: { mesma: 'acesso' } },
    { id: 'q10', pergunta: 'dá pra renovar o acesso depois dos 12 meses?', quem: 'Bruno', hora: '09:25', avatar: '👨‍💼', esperado: { mesma: 'nova' } },
    { id: 'q11', pergunta: 'consigo ver as aulas no celular, no ônibus? 🚌', quem: 'Fernanda', hora: '09:28', avatar: '👩‍💻', esperado: { mesma: 'celular' } },
    { id: 'q12', pergunta: 'tem como baixar as aulas pra ver offline no celular?', quem: 'Caio', hora: '09:31', avatar: '🧑‍🎤', esperado: { mesma: 'nova' } },
    { id: 'q13', pergunta: 'comprei ontem e me arrependi, ainda dá tempo de devolver?', quem: 'Renata', hora: '09:34', avatar: '👩‍🏫', esperado: { mesma: 'reembolso' } },
    { id: 'q14', pergunta: 'paguei o boleto ontem e ainda não liberou, é normal?', quem: 'Otávio', hora: '09:36', avatar: '👴', esperado: { mesma: 'boleto' } },
    { id: 'q15', pergunta: 'como faço pra parar de ser cobrado todo mês?', quem: 'Aline', hora: '09:39', avatar: '👩‍🔧', esperado: { mesma: 'cancelar' } },
    { id: 'q16', pergunta: 'posso pedir reembolso mesmo já tendo assistido metade do curso?', quem: 'Gustavo', hora: '09:41', avatar: '🧑‍🔬' },
  ],
};
