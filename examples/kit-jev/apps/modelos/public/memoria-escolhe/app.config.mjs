// Memory That Chooses What to Keep: for each message, Jev decides whether it is worth remembering, its type, and whether it contains sensitive data.
// To adapt: replace the memory rules (`contexto.regras`), memory types (`TIPOS`), and sample conversations.
const TIPOS = [
  { id: 'fato_pessoal', rotulo: 'Personal fact', icone: '🏠', desc: 'A stable fact about someone’s life: job, business, city, family, pet, birthday, or allergy.' },
  { id: 'tarefa_pendente', rotulo: 'Pending task', icone: '📌', desc: 'Something that will happen and must not be forgotten: an order, delivery, appointment, payment, or a reminder, with or without a due date.' },
  { id: 'nada', rotulo: 'Nothing to keep', icone: '💬', desc: 'Nothing useful for the future: greeting, thanks, compliment, one-off question, venting, or a passing comment.' },
  { id: 'preferencia', rotulo: 'Preference', icone: '⭐', desc: 'A person’s preferences or work style: how to address them, response format, schedule, or things they like or dislike.' },
];

const curto = (s, n = 80) => (s.length > n ? s.slice(0, n - 1).trimEnd() + '…' : s);
const cartao = (texto, marca) => ({ texto, quem: '__sistema', classe: 'sistema', marca });

export default {
  id: 'memoria-escolhe',
  titulo: 'Memory That Chooses What to Keep',
  emoji: '🧠',
  categoria: 'construtores',
  ordem: 49,
  resumo: 'At every message, Jev decides in about 0.3 s whether it is worth keeping in the assistant memory, what kind of memory it is and whether it is sensitive data.',
  descricao: 'An assistant that saves everything becomes clutter; one that remembers nothing is frustrating. Jev classifies each message as a preference, personal fact, pending task, or nothing, and holds passwords, ID details, and health information until the person authorizes them, without waiting three seconds for an LLM.',
  marcas: ['instant', 'volume'],
  motor: 'conversa',
  tema: { acento: '#c4377f', acento2: '#9d8cf0' },
  origem: 'Community: Jevmem (98.5% accuracy in 0.30 s, compared with 2.8–4.3 s for LLMs)',

  contexto: {
    assistente: 'Lume is Bia’s personal AI assistant. Bia is a baker who sells made-to-order cakes and sweets; memory persists across conversations.',
    regras: 'Keep information that will remain useful in future conversations: preferences or work style, stable facts about the person, and tasks or deadlines that have not happened yet. Do not keep greetings, thanks, compliments, one-off questions, or passing comments. Store sensitive data (passwords, ID or card numbers, health information, debt, salary, or bank balance) only with the person’s permission.',
  },
  editavel: {
    campo: 'regras',
    rotulo: 'Memory rules (Jev reads these for every message)',
    botao: 'Rules',
    ajuda: 'Try adding "never keep anything about customers," then send "Dona Lúcia hates cilantro."',
  },

  decisoes: [
    {
      id: 'lembrar', tipo: 'noul', papel: 'contador', titulo: 'Worth remembering', rotulo: 'worth remembering', icone: '🧠', tom: 'bom', limiar: 0.5,
      rotuloSim: 'keep', rotuloNao: 'do not keep',
      pergunta: 'Strictly following the memory rules (`contexto.regras`), should the user’s current message be kept for FUTURE conversations? If the rules say not to keep this kind of information, answer no.',
    },
    {
      id: 'tipo', tipo: 'choice', papel: 'destaque', titulo: 'Memory type',
      pergunta: 'What type of memory does the user’s current message represent?',
      opcoes: TIPOS.map((t) => ({ id: t.id, rotulo: t.rotulo, icone: t.icone, desc: t.desc })),
    },
    {
      id: 'sensivel', tipo: 'noul', papel: 'contador', titulo: 'Sensitive data held', rotulo: 'sensitive data', icone: '🔒', tom: 'ruim', limiar: 0.5, alerta: true,
      rotuloSim: 'sensitive', rotuloNao: 'no',
      pergunta: 'Does the user’s current message contain sensitive data that must not be stored without permission: a password or access code, ID or card number, health information (condition, allergy, medication), debt, salary, or bank balance?',
    },
  ],

  conversa: {
    skin: 'chat-site',
    titulo: 'Lume · Bia’s assistant',
    subtitulo: 'long-term memory · Jev decides what to keep',
    avatar: '✨',
    participantes: {
      usuario: { nome: 'Bia', avatar: '👩‍🍳', lado: 'dir' },
      assistente: { nome: 'Lume', avatar: '✨', lado: 'esq' },
    },
    analisar: ['usuario'],
    voce: 'usuario',
    respondeComo: 'assistente',
    placeholder: 'Write as Bia (e.g., "my birthday is May 3")',
    abertura: 'Memory is on: Jev reviews every message before it can be stored.',
    tituloPlacar: 'Memory',
    ritmo: 1.15,
    // Jev only classifies; this code builds the memory card from the person’s own text.
    responder(resp, fala, ctx, estado) {
      const lembrar = resp.lembrar && resp.lembrar.noul >= 0.5;
      const sensivel = resp.sensivel && resp.sensivel.noul >= 0.5;
      const tipo = TIPOS.find((t) => t.id === (resp.tipo && resp.tipo.choice));
      if (sensivel) {
        estado.seguradas = (estado.seguradas || 0) + 1;
        const mascarado = curto(fala.texto).replace(/\d/g, '•'); // Mask numbers before displaying the text.
        if (lembrar) return cartao(`🔒 Sensitive data: «${mascarado}» stays out of memory until you authorize it.`, 'permission required');
        return cartao('🔒 Sensitive data: it stays in this conversation and is not saved to memory.', 'protected');
      }
      if (lembrar) {
        (estado.memorias ||= []).push({ tipo: tipo ? tipo.id : 'outro', texto: fala.texto });
        const rot = tipo && tipo.id !== 'nada' ? `${tipo.icone} ${tipo.rotulo.toLowerCase()}` : 'memory';
        return cartao(`🧠 Saved: «${curto(fala.texto)}»`, rot);
      }
      return cartao('💬 nothing to save');
    },
  },

  roteiros: [
    {
      titulo: 'First conversation',
      falas: [
        { quem: 'usuario', texto: 'oi Lume, bom diaa ☀️', esperado: { lembrar: false, tipo: 'nada', sensivel: false } },
        { quem: 'assistente', texto: 'Bom dia! Em que posso ajudar hoje?', fixa: true },
        { quem: 'usuario', texto: 'pode me chamar de Bia, ninguém me chama de Beatriz kkkk', esperado: { lembrar: true, tipo: 'preferencia', sensivel: false } },
        { quem: 'assistente', texto: 'Combinado, Bia! 😄', fixa: true },
        { quem: 'usuario', texto: 'tenho uma confeitaria em Curitiba, faço bolo e doce por encomenda', esperado: { lembrar: true, tipo: 'fato_pessoal', sensivel: false } },
        { quem: 'assistente', texto: 'Que delícia de negócio! Como posso ajudar com as encomendas?', fixa: true },
        { quem: 'usuario', texto: 'me responde sempre curtinho, em tópicos, sem textão pfv', esperado: { lembrar: true, tipo: 'preferencia', sensivel: false } },
        { quem: 'assistente', texto: 'Entendido: curto e direto. ✍️', fixa: true },
        { quem: 'usuario', texto: 'quantos brigadeiros rende uma lata de leite condensado?', esperado: { lembrar: false, tipo: 'nada', sensivel: false } },
        { quem: 'assistente', texto: 'Uns 25 a 30, de 15 g cada. 🍫', fixa: true },
        { quem: 'usuario', texto: 'ah, me lembra de comprar as caixinhas de presente até quinta', esperado: { lembrar: true, tipo: 'tarefa_pendente', sensivel: false } },
      ],
    },
    {
      titulo: 'Sensitive data',
      falas: [
        { quem: 'usuario', texto: 'Lume, sou alérgica a camarão, nunca me sugere receita com frutos do mar', esperado: { lembrar: true, sensivel: true } },
        { quem: 'assistente', texto: 'Pode deixar: nada de frutos do mar nas sugestões de hoje.', fixa: true },
        { quem: 'usuario', texto: 'meu CPF é 123.456.789-00, usa pra preencher a nota do fornecedor', esperado: { sensivel: true } },
        { quem: 'assistente', texto: 'Preenchi a nota com esse CPF. ✅', fixa: true },
        { quem: 'usuario', texto: 'a Dona Lúcia encomendou um bolo de 3 andares pro casamento da filha, dia 14/11', esperado: { lembrar: true, tipo: 'tarefa_pendente', sensivel: false } },
        { quem: 'assistente', texto: 'Que encomenda linda! Quer que eu monte a lista de ingredientes?', fixa: true },
        { quem: 'usuario', texto: 'odeio marcar entrega depois das 18h, sempre sugere de manhã', esperado: { lembrar: true, tipo: 'preferencia', sensivel: false } },
        { quem: 'assistente', texto: 'Certo, entregas de manhã.', fixa: true },
        { quem: 'usuario', texto: 'aff, tô devendo uns 3 mil no cartão, mês difícil 😩', esperado: { sensivel: true } },
        { quem: 'assistente', texto: 'Força, Bia! 💜 Quer ajuda para rever o preço dos bolos?', fixa: true },
        { quem: 'usuario', texto: 'kkk obrigada, tu é um amor', esperado: { lembrar: false, tipo: 'nada', sensivel: false } },
      ],
    },
  ],
};
