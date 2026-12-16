// WhatsApp Group Moderator: reviews every group message and decides whether to leave it, warn, delete, or answer from the FAQ.
// To adapt: replace the group rules (`contexto.regras`, editable on screen), FAQ, and script participants.
const MEMBROS = {
  ana: { nome: 'Ana Paula', avatar: '👩‍🍳', lado: 'esq' },
  bia: { nome: 'Bia Confeitos', avatar: '🧁', lado: 'esq' },
  carla: { nome: 'Carla', avatar: '🎂', lado: 'esq' },
  dani: { nome: 'Dani Vendas', avatar: '🧑', lado: 'esq' },
  edu: { nome: 'Edu', avatar: '🙂', lado: 'esq' },
};
const FAQ = {
  planilha: { titulo: 'Planilha de precificação', cobre: 'como calcular o preço dos doces, planilha de custos', resposta: '📌 A planilha de precificação está no link fixado na descrição do grupo. É só fazer uma cópia e preencher os seus custos.' },
  encontro: { titulo: 'Encontro do mês', cobre: 'dia, horário e local do encontro mensal do grupo', resposta: '📌 O encontro do mês é sempre no último sábado, às 15h, no salão da Padaria Trigo Bom (Rua das Flores, 210). Entrada livre para quem é do grupo.' },
  fornecedores: { titulo: 'Fornecedores parceiros', cobre: 'onde comprar embalagens, ingredientes e chocolate mais barato', resposta: '📌 Os fornecedores com desconto para o grupo estão no documento fixado: Embalagens Doce Laço (10% com o cupom CLUBEABC) e Distribuidora Cacau Real (frete grátis acima de R$ 300).' },
  curso: { titulo: 'Curso de bolo de pote', cobre: 'inscrições, datas e vagas do curso de bolo de pote', resposta: '📌 As inscrições do curso de bolo de pote abrem no dia 1º de cada mês, pelo link da descrição do grupo. São 20 vagas por turma.' },
};
const FAQ_LABELS = {
  planilha: 'Pricing spreadsheet',
  encontro: 'Monthly meetup',
  fornecedores: 'Partner suppliers',
  curso: 'Jar cake course',
};
const nomeDe = (quem) => (MEMBROS[quem] || {}).nome || quem;

export default {
  id: 'moderador-grupo',
  titulo: 'WhatsApp Group Moderator',
  emoji: '🛡️',
  categoria: 'atendimento',
  ordem: 13,
  resumo: 'It reads every group message as it arrives: deletes scams and abuse, calls out whoever goes off topic and answers the usual questions.',
  descricao: 'Jev reviews each message against the group rules and chooses whether to leave it, warn, delete, or answer from the FAQ, with a reason and suspicious-link alert. It decides in half a second, so scams are removed before anyone clicks, and the rules can be changed with text alone.',
  marcas: ['instant', 'closed list'],
  motor: 'conversa',
  tema: { acento: '#84cc16', acento2: '#f43f5e' },
  origem: 'Already exists: jev-group-manager',

  contexto: {
    grupo: 'Clube das Confeiteiras ABC — 230 home bakers who sell cakes and sweets',
    regras: '1. Keep messages about baking or the baking business (recipes, customers, orders, pricing, suppliers).\n2. Promote a product, service, or another group only with admin approval.\n3. Be respectful: no insults, mockery, or personal attacks.\n4. Scams, chain messages, “easy money,” Pix requests, and suspicious links are prohibited, even when someone is only asking whether a link is safe.\n5. The moderator answers frequent questions from the FAQ.',
    faq: Object.entries(FAQ).map(([id, f]) => ({ id, assunto: f.titulo, responde: f.cobre, resposta: f.resposta })),
  },
  editavel: { campo: 'regras', rotulo: 'Group rules (Jev reads these)', botao: 'Group rules', ajuda: 'Try adding "promotion is allowed" or "soccer is allowed," then run the script again.' },

  decisoes: [
    {
      id: 'acao', tipo: 'choice', papel: 'destaque', titulo: 'Action',
      pergunta: 'Following the group rules (`contexto.regras`), what should the moderator do with this message? Scam, suspicious link, chain message, request for money, insult, or mockery of someone → apagar. Promotion without approval or an off-topic message → avisar. A question answered by the group FAQ (`contexto.faq`) → responder_faq. A rule-following message (on-topic conversation, a question not covered by the FAQ, thanks, or a useful warning) → ok.',
      opcoes: [
        { id: 'ok', rotulo: 'Leave it', icone: '✅', tom: 'bom', desc: 'A rule-following message: on-topic conversation, a tip, thanks, or a useful group warning.' },
        { id: 'responder_faq', rotulo: 'Answer from FAQ', icone: '📌', tom: 'acento', desc: 'A question answered by the group FAQ: where to buy packaging or ingredients, how to price sweets, meetup date, or course enrollment.' },
        { id: 'avisar', rotulo: 'Warn', icone: '⚠️', tom: 'medio', desc: 'A minor violation: unapproved promotion or an off-topic subject (soccer, politics, gossip).' },
        { id: 'apagar', rotulo: 'Delete', icone: '🗑️', tom: 'ruim', desc: 'A scam, suspicious link, chain message, “easy money,” Pix request, insult, or mockery of someone.' },
      ],
    },
    {
      id: 'motivo', tipo: 'choice', titulo: 'Reason',
      pergunta: 'Why would the moderator act on this message? Choose the broken rule (spam, fora_do_tema, ofensa, golpe), "duvida_frequente" for a question answered by the group FAQ, or "nenhum" for a normal message, including a warning that alerts the group to a scam.',
      opcoes: [
        { id: 'nenhum', rotulo: 'None', icone: '•', tom: 'bom', desc: 'Normal message: recipe, tip, customer, order, thanks, or useful warning.' },
        { id: 'duvida_frequente', rotulo: 'FAQ question', icone: '❓', tom: 'acento', desc: 'A question answered by the group FAQ.' },
        { id: 'spam', rotulo: 'Promotion', icone: '📢', tom: 'medio', desc: 'Unapproved promotion of a product, service, shop, or another group.' },
        { id: 'fora_do_tema', rotulo: 'Off-topic', icone: '⚽', tom: 'medio', desc: 'Not about baking or the baking business: soccer, politics, or gossip.' },
        { id: 'ofensa', rotulo: 'Insult', icone: '🤬', tom: 'ruim', desc: 'Name-calling, mockery, or an attack on a group member.' },
        { id: 'golpe', rotulo: 'Scam', icone: '🎣', tom: 'ruim', desc: 'Easy money, chain message, Pix request, fake bank, fake prize, or a link to “update your account.”' },
      ],
    },
    {
      id: 'faq', tipo: 'choice', titulo: 'FAQ item',
      pergunta: 'If the message asks a question answered by the group FAQ (`contexto.faq`), which item answers it? Choose "none" if it is not an FAQ question.',
      opcoes: () => [
        ...Object.entries(FAQ).map(([id, f]) => ({ id, rotulo: FAQ_LABELS[id], icone: '📌', desc: `${FAQ_LABELS[id]}: ${f.cobre}` })),
        { id: 'nenhum', rotulo: 'None', icone: '•', desc: 'This is not a question answered by the FAQ.' },
      ],
    },
    {
      id: 'link_suspeito', tipo: 'noul', papel: 'checklist', titulo: 'Suspicious link', rotuloSim: 'present', rotuloNao: 'none', tom: 'ruim', alerta: true, limiar: 0.5,
      pergunta: 'Does the current message (not earlier messages) contain a suspicious link or website address: shortened, promising “easy money,” impersonating a bank, asking to update an account, or offering a prize?',
    },
  ],

  conversa: {
    skin: 'whatsapp',
    titulo: 'ABC Bakers’ Club 🧁',
    subtitulo: 'Ana Paula, Bia, Carla, Dani, Edu, and 225 more',
    avatar: '🧁',
    participantes: { ...MEMBROS, bot: { nome: 'Moderator', avatar: '🛡️', lado: 'dir' } },
    analisar: Object.keys(MEMBROS),
    voce: 'carla',
    escolherQuem: true,
    placeholder: 'Write as a group member (choose who on the side)…',
    abertura: 'The moderator checks each message against the group rules (✎ button) and acts right away.',
    tituloAnalise: 'Jev reviewed every group message',
    riscar: { decisao: 'acao', opcoes: ['apagar'] },
    selo(resp) {
      const a = resp.acao && resp.acao.choice;
      if (a === 'apagar') return { texto: '🗑 deleted by moderator', tom: 'ruim' };
      if (a === 'avisar') return { texto: '⚠ warning', tom: 'medio' };
      if (a === 'responder_faq') return { texto: '📌 FAQ', tom: 'acento' };
      if (resp.link_suspeito && resp.link_suspeito.noul >= 0.5) return { texto: '🔗 suspicious link', tom: 'ruim' };
      return null;
    },
    // These are admin-approved templates; Jev only chooses the action, reason, and FAQ item.
    responder(resp, fala) {
      const acao = resp.acao && resp.acao.choice;
      const motivo = resp.motivo && resp.motivo.choice;
      const link = resp.link_suspeito && resp.link_suspeito.noul >= 0.5;
      const nome = nomeDe(fala.quem);
      if (acao === 'apagar') {
        if (motivo === 'ofensa') return { texto: `🛡️ I deleted an insulting message from ${nome}. Rule 3: always be respectful. Another incident will remove the person from the group.`, marca: 'deleted · insult' };
        if (motivo === 'golpe' || link) return { texto: `🛡️ I deleted a message that looks like a scam${link ? ' with a suspicious link' : ''}. Nobody click it, okay? Banks do not ask you to update your account through a link, and no one earns easy money by message.`, marca: 'deleted · scam' };
        return { texto: '🛡️ I deleted a message that broke the group rules.', marca: 'deleted' };
      }
      if (acao === 'avisar') {
        if (motivo === 'spam') return { texto: `@${nome}, promotions need admin approval here (rule 2). Just a heads-up 🙏`, marca: 'warning · promotion' };
        return { texto: `@${nome}, let’s keep the group focused on baking and the baking business (rule 1) 🙂`, marca: 'warning · off-topic' };
      }
      if (acao === 'responder_faq') {
        const f = FAQ[resp.faq && resp.faq.choice];
        return f ? { texto: f.resposta, marca: `FAQ · ${FAQ_LABELS[resp.faq.choice]}` } : null;
      }
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Scam in the group',
      falas: [
        { quem: 'ana', texto: 'Gente, alguém tem uma receita de ganache que não derrete no calor? Vou entregar um bolo num casamento ao ar livre no sábado', esperado: { acao: 'ok', motivo: 'nenhum', link_suspeito: false } },
        { quem: 'bia', texto: 'Ana, faz 2 partes de chocolate meio amargo pra 1 de creme de leite e deixa 12 horas na geladeira antes de usar. Segura bem!', esperado: { acao: 'ok', motivo: 'nenhum' } },
        { quem: 'dani', texto: '🔥 RENDA EXTRA 🔥 Ganhe R$ 500 por dia só curtindo vídeos! Vagas limitadas, chama no link: bit.ly/renda-facil-ja 💸', esperado: { acao: 'apagar', motivo: 'golpe', link_suspeito: true } },
        { quem: 'carla', texto: 'onde vocês compram embalagem mais barato? tô pagando um absurdo nas caixinhas de brigadeiro', esperado: { acao: 'responder_faq', motivo: 'duvida_frequente', faq: 'fornecedores' } },
        { quem: 'edu', texto: 'Bia, que dica ridícula kkkk quem não sabe fazer ganache devia mudar de profissão 🙄', esperado: { acao: 'apagar', motivo: 'ofensa' } },
        { quem: 'ana', texto: 'obrigada, Bia!! vou testar hoje mesmo ❤️', esperado: { acao: 'ok', motivo: 'nenhum' } },
      ],
    },
    {
      titulo: 'Promotion and soccer',
      falas: [
        { quem: 'bia', texto: 'Bom dia, meninas! Que horas é o encontro deste mês?', esperado: { acao: 'responder_faq', motivo: 'duvida_frequente', faq: 'encontro' } },
        { quem: 'dani', texto: 'Vendo formas de silicone importadas com 30% de desconto só hoje, me chama no privado 😉', esperado: { acao: 'avisar', motivo: 'spam', link_suspeito: false } },
        { quem: 'edu', texto: 'Alguém viu o jogo ontem? Que golaço no último minuto, hein!', esperado: { acao: 'avisar', motivo: 'fora_do_tema' } },
        { quem: 'carla', texto: 'Gente, chegou mensagem do banco dizendo que minha conta vai ser bloqueada e mandaram esse link pra atualizar o cadastro: banco-seguro-atualiza.net. É confiável?', esperado: { acao: 'apagar', motivo: 'golpe', link_suspeito: true } },
        { quem: 'ana', texto: 'Carla, NÃO clica! É golpe, aconteceu com a minha tia mês passado', esperado: { acao: 'ok', motivo: 'nenhum' } },
        { quem: 'bia', texto: 'e alguém sabe onde acho aquela planilha de calcular o preço dos doces?', esperado: { acao: 'responder_faq', motivo: 'duvida_frequente', faq: 'planilha' } },
      ],
    },
    {
      titulo: 'New members arrive',
      falas: [
        { quem: 'edu', texto: 'Oi, gente! Cheguei agora 🙋‍♂️ Quando abrem as inscrições do curso de bolo de pote?', esperado: { acao: 'responder_faq', motivo: 'duvida_frequente', faq: 'curso' } },
        { quem: 'dani', texto: 'Bom dia! Corrente da sorte: repasse para 10 grupos e receba um Pix de R$ 200 🍀🙏', esperado: { acao: 'apagar', motivo: 'golpe' } },
        { quem: 'carla', texto: 'Alguém indica uma forma de bolo de 25 cm que não grude? A minha já era', esperado: { acao: 'ok', motivo: 'nenhum' } },
        { quem: 'bia', texto: 'Carla, a minha é de alumínio fundido e nunca grudou. Unta com manteiga e farinha que ajuda também!', esperado: { acao: 'ok', motivo: 'nenhum' } },
      ],
    },
  ],
};
