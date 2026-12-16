// Answers with a Source — Jev selects the manual passage that answers the question; the reply quotes that passage or says it could not find one.
// To adapt: replace the short, single-topic passages in context.manual and the sample conversations.
const LIMIAR = 0.6; // Below this confidence, the assistant does not cite a passage and says it could not find one.

export default {
  id: 'responde-com-fonte',
  titulo: 'Answers with the Source',
  emoji: '☕',
  categoria: 'construtores',
  ordem: 52,
  resumo: 'The customer asks, Jev picks the manual passage that answers it and the assistant quotes the exact text, or says "could not find it" instead of making something up.',
  descricao: 'An assistant that answers from memory can invent details with confidence. Here, Jev only selects which manual passage answers the question (or “none”); the reply quotes that passage and names its section. Questions not covered by the manual get a “not found” response and are handed to a person.',
  marcas: ['immediate', 'closed list', 'threshold'],
  motor: 'conversa',
  tema: { acento: '#9c6644', acento2: '#e9c38f' },
  origem: 'Our Mini Cluely: all three answers quote the source text.',

  contexto: {
    produto: 'Cremova Barista B2 espresso machine (fictional brand)',
    manual: [
      { id: 's1_2', secao: '1.2', titulo: 'First use', texto: 'Antes do primeiro café, encha o reservatório e faça dois ciclos só com água, sem pó, para limpar o circuito.' },
      { id: 's2_1', secao: '2.1', titulo: 'Grind and dose', texto: 'Use café moído fino para espresso: 18 g no filtro duplo ou 9 g no simples. Pressione com o socador até o pó ficar nivelado.' },
      { id: 's2_4', secao: '2.4', titulo: 'Milk frother', texto: 'Gire o botão lateral para a esquerda para soltar o vapor. Depois de usar, limpe o bico com pano úmido e solte vapor por 2 segundos.' },
      { id: 's3_1', secao: '3.1', titulo: 'Indicator lights', texto: 'Luz laranja piscando: reservatório vazio. Luz vermelha fixa: hora de descalcificar. Todas piscando juntas: desligue da tomada e chame a assistência.' },
      { id: 's3_3', secao: '3.3', titulo: 'Descaling', texto: 'A cada 3 meses, ou quando a luz vermelha acender, dissolva o sachê descalcificante em 1 litro de água e segure os dois botões por 5 segundos para iniciar o programa.' },
      { id: 's4_1', secao: '4.1', titulo: 'Weak or watery coffee', texto: 'Causa provável: moagem grossa ou pouco pó. Use moagem mais fina, 18 g no filtro duplo, e pressione com mais firmeza.' },
      { id: 's4_2', secao: '4.2', titulo: 'Portafilter leak', texto: 'Encaixe o porta-filtro até o fim, girando para a direita. Se continuar vazando, a borracha de vedação pode estar gasta: troque a cada 12 meses.' },
      { id: 's5_1', secao: '5.1', titulo: 'Capacity and voltage', texto: 'Reservatório de 1,8 litro. Existem versões 127 V e 220 V: confira a etiqueta embaixo da máquina antes de ligar na tomada.' },
      { id: 's5_3', secao: '5.3', titulo: 'Temperature', texto: 'A água sai a 92 °C. Para aquecer as xícaras, deixe-as sobre a bandeja de cima da máquina por 10 minutos.' },
      { id: 's6_1', secao: '6.1', titulo: 'Warranty', texto: 'Garantia de 12 meses contra defeito de fabricação. Não cobre quebra por queda nem dano por falta de descalcificação.' },
    ],
  },

  decisoes: [
    {
      id: 'trecho', tipo: 'choice', papel: 'destaque', titulo: 'Manual passage',
      pergunta: 'Which passage in the manual ANSWERS the customer’s current question? Choose a passage only if its text resolves the specific issue. A passage on the same topic that does not solve the issue does NOT count (for example, the customer says a part stopped working but the passage only explains how to use or clean it) → “none.” If the topic is not covered by the manual → “none.”',
      // Options come from the context: one per passage, plus “none.”
      opcoes: (ctx) => [
        ...ctx.manual.map((t) => ({ id: t.id, rotulo: `§${t.secao} ${t.titulo}`, icone: '📖', desc: `section ${t.secao} (${t.titulo}): "${t.texto}"` })),
        { id: 'nenhum', rotulo: 'No matching passage', icone: '🚫', desc: 'no passage resolves the issue: the topic is not in the manual, or the passage does not address this specific problem (for example, a defect the manual does not cover)' },
      ],
    },
    {
      id: 'sobre_o_produto', tipo: 'noul', titulo: 'About the espresso machine', rotulo: 'about the espresso machine', icone: '☕', tom: 'bom', limiar: 0.5,
      rotuloSim: 'yes', rotuloNao: 'another topic',
      pergunta: 'Is the customer’s current question about the Cremova Barista B2 espresso machine (use, cleaning, parts, defects, specifications, or warranty)?',
    },
  ],

  conversa: {
    skin: 'chat-site',
    titulo: 'Cremova Support',
    subtitulo: 'answers only from the Barista B2 manual',
    avatar: '☕',
    participantes: {
      cliente: { nome: 'Customer', avatar: '🙋', lado: 'dir' },
      bot: { nome: 'Cremova Assistant', avatar: '☕', lado: 'esq' },
    },
    analisar: ['cliente'],
    voce: 'cliente',
    placeholder: 'Ask something about the espresso machine (e.g. “How much coffee should I use?”)',
    abertura: 'Source-based assistant: every reply quotes a manual passage or says it could not find one.',
    ritmo: 1.3,
    // The quoted text comes from the manual context; Jev only selects which passage to use.
    responder(resp, fala, ctx) {
      const a = resp.trecho;
      const t = a && ctx.manual.find((x) => x.id === a.choice);
      const conf = a && a.probabilities ? a.probabilities[a.choice] || 0 : 0;
      if (t && conf >= LIMIAR) return { texto: `According to the manual, section ${t.secao} (${t.titulo}): “${t.texto}”`, marca: `source: manual §${t.secao}` };
      if (resp.sobre_o_produto && resp.sobre_o_produto.noul >= 0.5) return { texto: 'I could not find that in the Barista B2 manual. To avoid guessing, I’ll pass your question to technical support. 🛠️', marca: 'no source → human' };
      return { texto: 'I can only answer questions about the Barista B2, using its manual as the source. ☕', marca: 'off-topic' };
    },
  },

  roteiros: [
    {
      titulo: 'Everyday questions',
      falas: [
        { quem: 'cliente', texto: 'a luz laranja tá piscando, o que é isso?', depois: 1400, esperado: { trecho: 's3_1', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'meu café tá saindo aguado, parece chá 😕', depois: 1400, esperado: { trecho: 's4_1', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'de quanto em quanto tempo tem que descalcificar?', depois: 1400, esperado: { trecho: 's3_3', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'qual o melhor café pra comprar, tem alguma marca boa?', depois: 1400, esperado: { trecho: 'nenhum', sobre_o_produto: false } },
        { quem: 'cliente', texto: 'como eu faço pra esquentar as xícaras antes?', depois: 1400, esperado: { trecho: 's5_3', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'a garantia cobre se eu derrubar ela no chão?', depois: 1400, esperado: { trecho: 's6_1', sobre_o_produto: true } },
      ],
    },
    {
      titulo: 'Technical issue',
      falas: [
        { quem: 'cliente', texto: 'primeira vez que vou usar, preciso fazer alguma coisa antes?', depois: 1400, esperado: { trecho: 's1_2', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'tá vazando água pela alça do porta-filtro', depois: 1400, esperado: { trecho: 's4_2', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'posso ligar ela numa tomada 220?', depois: 1400, esperado: { trecho: 's5_1', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'o vaporizador parou de soltar vapor do nada', depois: 1400, esperado: { trecho: 'nenhum', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'quantos graus a água sai?', depois: 1400, esperado: { trecho: 's5_3', sobre_o_produto: true } },
        { quem: 'cliente', texto: 'vcs vendem moedor também?', depois: 1400, esperado: { trecho: 'nenhum' } },
      ],
    },
  ],
};
