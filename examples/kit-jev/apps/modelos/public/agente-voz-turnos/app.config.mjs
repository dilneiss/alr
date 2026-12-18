// Agente de Voz que Sabe Quando Falar — a fala do cliente chega em pedaços e o Jev decide: esperar, continuar, parar ou responder.
// Para adaptar: troque o negócio e os roteiros. Na vida real, o texto da resposta vem do seu agente (LLM); o campo "agente" de cada fala é só para a demonstração.
const ROTEIROS = [
  {
    titulo: 'A pause to think',
    falas: [
      { quem: 'bot', fixa: true, texto: 'Pet Shop Bicho Feliz, boa tarde! Aqui é a assistente virtual. Como posso ajudar?' },
      { quem: 'cliente', texto: 'Oi, boa tarde! Eu queria saber se…', esperado: { tipo_som: 'pausa_para_pensar', terminou_de_falar: false } },
      { quem: 'cliente', texto: 'é… se vocês têm horário pra banho amanhã.', agente: 'Yes, we do! Tomorrow at 10 a.m. or 3 p.m. Which works better?', esperado: { tipo_som: ['pergunta', 'fim_de_frase'], terminou_de_falar: true } },
      { quem: 'cliente', texto: 'Às dez. Ele é um golden bem grande, tá?', agente: 'Got it: bath tomorrow at 10 a.m. for a large golden retriever. What is his name?', esperado: { tipo_som: 'fim_de_frase', terminou_de_falar: true } },
      { quem: 'cliente', texto: 'Thor.', agente: 'Thor is all set. See you tomorrow! 🐾', esperado: { tipo_som: 'fim_de_frase', terminou_de_falar: true } },
    ],
  },
  {
    titulo: 'Uh-huh × hold on',
    falas: [
      { quem: 'bot', fixa: true, texto: 'O banho completo funciona assim: você deixa o Thor às dez, a gente dá banho, seca e escova…' },
      { quem: 'cliente', texto: 'uhum', agente: '…then we trim his nails, clean his ears, and finish with a light fragrance.', esperado: { tipo_som: 'concordancia', terminou_de_falar: false } },
      { quem: 'cliente', texto: 'não, não, peraí', esperado: { tipo_som: 'interrupcao', terminou_de_falar: false } },
      { quem: 'cliente', texto: 'Perfume não, que ele tem alergia, tá?', agente: 'Understood! No fragrance for Thor. Anything else?', esperado: { tipo_som: 'fim_de_frase', terminou_de_falar: true } },
      { quem: 'cliente', texto: 'Não, é só isso. Obrigada!', agente: 'You are welcome! See you tomorrow at 10 a.m. 🐾', esperado: { tipo_som: 'fim_de_frase', terminou_de_falar: true } },
    ],
  },
  {
    titulo: 'Someone else in the room',
    falas: [
      { quem: 'bot', fixa: true, texto: 'Para fechar: o banho do Thor fica amanhã às 10h. Posso te passar o valor?' },
      { quem: 'cliente', texto: 'Júlia, abaixa a TV, por favor!', esperado: { tipo_som: 'outro', terminou_de_falar: false } },
      { quem: 'cliente', texto: 'Desculpa! Pode falar.', agente: 'A full bath for a large dog costs R$ 95, payable at pickup.', esperado: { tipo_som: 'fim_de_frase', terminou_de_falar: true } },
      { quem: 'cliente', texto: 'Hum… deixa eu ver se…', esperado: { tipo_som: 'pausa_para_pensar', terminou_de_falar: false } },
      { quem: 'cliente', texto: 'se dá pra pagar no Pix?', agente: 'Yes! You can pay by Pix at the counter when you pick him up.', esperado: { tipo_som: 'pergunta', terminou_de_falar: true } },
    ],
  },
];
// o que o agente diz em cada fala da demonstração (na vida real, quem escreve é o seu agente)
const FALA_DO_AGENTE = Object.fromEntries(ROTEIROS.flatMap((r) => r.falas.filter((f) => f.agente).map((f) => [f.texto, f.agente])));

const TIPOS = [
  { id: 'concordancia', rotulo: 'Acknowledgment', icone: '👍', tom: 'bom', desc: 'a short sign that the person is listening while the agent speaks ("uh-huh", "yeah", "I see", "right"); does not ask for a turn' },
  { id: 'interrupcao', rotulo: 'Interruption', icone: '✋', tom: 'ruim', desc: 'a SHORT request for the agent to stop speaking and listen, said while it is talking ("hold on", "no, no", "wait", "whoa"); does not say what they want yet' },
  { id: 'pergunta', rotulo: 'Question', icone: '❓', tom: 'acento', desc: 'a complete question that expects an answer ("are you open on Saturday?", "how much is it?")' },
  { id: 'pausa_para_pensar', rotulo: 'Thinking pause', icone: '💭', tom: 'medio', desc: 'a sentence that stops midway or a hesitation: ends with "if…", "that…", "um…", "let me see…"' },
  { id: 'fim_de_frase', rotulo: 'End of sentence', icone: '✅', tom: 'acento', desc: 'a complete sentence that states, asks, corrects, or answers something ("ten works", "his name is Thor", "no fragrance, he is allergic", "go ahead")' },
  { id: 'outro', rotulo: 'Someone else', icone: '🔇', tom: 'info', desc: 'speaking to someone else in the room, coughing, or background noise ("Julia, turn down the TV!")' },
];
const sistema = (texto) => ({ texto, quem: '__sistema', classe: 'sistema' });

export default {
  id: 'agente-voz-turnos',
  titulo: 'A Voice Agent That Knows When to Speak',
  emoji: '🎙️',
  categoria: 'voz',
  ordem: 62,
  resumo: 'The voice agent waits while you think, keeps going when you say "uh-huh", and stops the moment you say "hold on".',
  descricao: 'Each speech segment goes to Jev, which decides in about 0.3 seconds whether the person has finished and what kind of sound it was: acknowledgment, interruption, question, thinking pause, or end of sentence. That is what separates an agent that talks over customers from one that has a conversation.',
  marcas: ['instant', 'threshold'],
  motor: 'conversa',
  tema: { acento: '#c084fc', acento2: '#f0abfc' },

  contexto: {
    negocio: 'Bicho Feliz Pet Shop (fictional): voice booking for baths and grooming',
    canal: 'phone call; the customer speech arrives transcribed in segments at each pause',
    regra: 'The agent speaks only when the person is done. "Uh-huh" does not interrupt the agent; "hold on" interrupts it right away.',
  },

  decisoes: [
    {
      id: 'tipo_som', tipo: 'choice', papel: 'destaque', titulo: 'Type of utterance',
      pergunta: 'Que tipo de som é a fala atual do cliente, pensando no que o agente de voz deve fazer agora? Leve em conta o que o agente vinha falando: "uhum" enquanto ele explica é concordância; "peraí" é interrupção; uma palavra só que responde à pergunta do agente (como um nome) é fim de frase.',
      opcoes: TIPOS,
    },
    {
      id: 'terminou_de_falar', tipo: 'noul', titulo: 'Finished speaking?', rotuloSim: 'agent’s turn', rotuloNao: 'wait', tom: 'bom', limiar: 0.5,
      pergunta: 'O cliente TERMINOU o que queria dizer e agora espera o agente falar? Regra: a resposta é SIM sempre que a fala é uma frase completa: pergunta, pedido, correção, resposta à pergunta do agente (mesmo de uma palavra só) ou "pode falar". A resposta é NÃO só nestes casos: (1) a frase parou no meio ("eu queria saber se…"); (2) hesitação ("é…", "deixa eu ver"); (3) sinal de que só está ouvindo ("uhum", "sei"); (4) interrupção curta para tomar a palavra ("peraí", "não, não"); (5) fala dirigida a outra pessoa da casa.',
    },
  ],

  conversa: {
    skin: 'ligacao',
    titulo: 'Bicho Feliz · Voice Agent',
    subtitulo: 'Jev decides whose turn it is to speak',
    avatar: '🐾',
    abertura: '🎧 Each speech segment arrives when the customer pauses. Jev decides what the agent should do.',
    participantes: {
      cliente: { nome: 'Customer', avatar: '🙂', lado: 'esq' },
      bot: { nome: 'Voice agent', avatar: '🐾', lado: 'dir' },
    },
    analisar: ['cliente'],
    voce: 'cliente',
    placeholder: 'Say a short segment (e.g. "I was wondering…" or "uh-huh")',
    tituloPlacar: 'Current turn',
    selo(resp) {
      const t = TIPOS.find((x) => x.id === (resp.tipo_som && resp.tipo_som.choice));
      return t ? { texto: t.rotulo, tom: t.tom, icone: t.icone } : null;
    },
    responder(resp, fala) {
      const tipo = resp.tipo_som && resp.tipo_som.choice;
      if (resp.terminou_de_falar && resp.terminou_de_falar.noul >= 0.5) {
        return { texto: FALA_DO_AGENTE[fala.texto] || '(Your agent’s response goes here; Jev only decided it is now their turn.)', marca: '🎙 agent’s turn' };
      }
      if (tipo === 'interrupcao') return sistema('✋ [the agent stops speaking and listens right away]');
      if (tipo === 'outro') return sistema('🔇 [the agent waits: that was meant for someone else]');
      if (tipo === 'concordancia') {
        const segue = FALA_DO_AGENTE[fala.texto];
        return [sistema(`▶ [the agent continues: "${fala.texto}" is only an acknowledgment]`), ...(segue ? [segue] : [])];
      }
      return sistema('⏸ [the agent waits: the sentence is not finished yet]');
    },
  },

  roteiros: ROTEIROS,
};
