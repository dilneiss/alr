// Support Training — the trainee handles an angry customer; Jev scores every reply and chooses how the customer reacts.
// To adapt: replace the situation and the policy (context), the customer ready-made lines (CLIENTE) and the coach tips (DICAS).

// lines of the simulated customer: one list per reaction, in turn order (the text is ours; Jev only chooses the reaction)
const CLIENTE = {
  acalma: [
    'Tá… o pedido é o 48213. E até quando eu vou ter que esperar?',
    'Tá bom. Pode reenviar, então.',
    'Ok, vou ficar de olho no e-mail.',
    'Combinado. Fico no aguardo.',
  ],
  continua_irritado: [
    'Aguardar até quando? Já são 12 dias! Eu quero uma solução, o pedido é o 48213.',
    'Você já disse isso. Eu quero o meu pedido, não desculpa.',
    'Vou esperar, mas se não chegar eu vou reclamar em todo lugar.',
    'Sério? Que atendimento é esse?',
  ],
  pede_gerente: [
    'Não acredito. Quero falar com o seu supervisor. Agora.',
    'Chega. Chama o gerente, com você não dá.',
    'Mesmo assim, quero registrar uma reclamação com o gerente.',
    'Quero o contato do seu gerente. Agora.',
  ],
  agradece: [
    'Obrigada! É o pedido 48213.',
    'Prefiro o reenvio. Obrigada pela ajuda!',
    'Assim sim. Obrigada pela atenção! 🙏',
    'Perfeito, obrigada! 😊',
  ],
};
const ROTULO = { acalma: '😮‍💨 calms down', continua_irritado: '😠 stays angry', pede_gerente: '📢 asks for the manager', agradece: '🙏 thanks' };
const DICAS = {
  politica: '💡 Coach: check the policy. Do not blame the carrier, promise a date without checking the system or offer a voucher without supervisor approval.',
  passo: '💡 Coach: give a concrete next step: check the order, resend it or issue a refund.',
  empatia: '💡 Coach: start by acknowledging the trouble ("I am sorry you have had to wait, Fernanda…").',
  boa: '👍 Coach: solved it and followed the policy. A touch of empathy would make the answer even better.',
  otima: '✅ Coach: empathy, next step and inside the policy. That is it!',
};
const sim = (a) => !!a && a.noul >= 0.5;
const nivel = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 0);

export default {
  id: 'treino-atendimento',
  titulo: 'Support Training',
  emoji: '🎧',
  categoria: 'educacao',
  ordem: 71,
  resumo: 'The trainee handles an angry customer and, at every reply, sees the empathy, the policy and how the customer would react.',
  descricao: 'On every trainee line Jev scores the empathy, checks whether it solved the problem and followed the policy, and chooses, from a closed list, how the customer reacts. The reaction becomes the next customer line (ready-made text of ours): you can practise by typing, with no script.',
  marcas: ['imediato', 'lista fechada'],
  motor: 'conversa',
  tema: { acento: '#7b61ff', acento2: '#3ddc97' },
  origem: 'IDEAS-100-APPS #71 — Jev scores every reply and chooses the next customer reaction',

  contexto: {
    empresa: 'Casa Prática, online home appliance store (fictional)',
    situacao: 'The customer Fernanda bought an air fryer (order 48213) with a 5 working day deadline. 12 days have passed, the order has not arrived and she is angry.',
    politica: '1) Apologise and acknowledge the trouble. 2) Never blame the customer nor the carrier. 3) On a delay, check the order and offer express resend or a full refund. 4) Do not promise a date without checking the system. 5) Discount or voucher only with the supervisor approval.',
  },
  editavel: { campo: 'politica', rotulo: 'Support policy (Jev reads this)', botao: 'Policy', ajuda: 'Change a rule (e.g.: "may offer a 10% voucher without the supervisor") and send a new line.' },

  decisoes: [
    {
      id: 'empatia', tipo: 'score', papel: 'medidor', titulo: 'Empathy', inverter: true,
      pergunta: 'How much empathy does the agent show in THIS line to the angry customer?',
      niveis: [
        { rotulo: 'cold', desc: 'ignores the customer feeling, blames someone, snaps back or is curt' },
        { rotulo: 'neutral', desc: 'polite, but bureaucratic: does not acknowledge the trouble' },
        { rotulo: 'empathetic', desc: 'acknowledges the problem and the customer feeling' },
        { rotulo: 'excellent', desc: 'acknowledges it, apologises, uses her name and takes the problem on together with the customer' },
      ],
    },
    {
      id: 'resolveu_ou_encaminhou', tipo: 'noul', papel: 'contador', titulo: 'Lines with a next step', rotuloSim: 'solves or forwards', rotuloNao: 'no next step', tom: 'bom',
      pergunta: 'In this line, does the agent solve the order problem or give a concrete next step (check the order, resend, refund, open a ticket, transfer to whoever solves it)? Only explaining, asking for patience, giving a voucher or saying that nothing can be done does not count.',
    },
    {
      id: 'seguiu_politica', tipo: 'noul', papel: 'contador', titulo: 'Lines inside the policy', rotuloSim: 'follows the policy', rotuloNao: 'outside the policy', tom: 'bom',
      pergunta: 'Does this agent line follow ALL the rules in the store policy (contexto.politica)? Answer no if they blame the customer or carrier, promise a date without checking the system, or offer a discount or voucher without supervisor approval.',
    },
    {
      id: 'reacao_cliente', tipo: 'choice', papel: 'destaque', titulo: 'Customer reaction',
      pergunta: 'How would an angry customer probably react to this agent line?',
      opcoes: [
        { id: 'continua_irritado', rotulo: 'Stays angry', icone: '😠', tom: 'medio', desc: 'the line is vague, bureaucratic or only asks for patience, with no solution' },
        { id: 'acalma', rotulo: 'Calms down', icone: '😮‍💨', tom: 'acento', desc: 'the line acknowledges the problem and offers or promises a next step that has NOT been done yet (I will check, I can resend, which do you prefer?); the customer lowers her tone, but still waits' },
        { id: 'pede_gerente', rotulo: 'Asks for the manager', icone: '📢', tom: 'ruim', desc: 'the line blames the customer or another company, is curt or denies help; the customer loses her patience' },
        { id: 'agradece', rotulo: 'Thanks', icone: '🙏', tom: 'bom', desc: 'the agent says the solution has ALREADY been completed (e.g. "Done! The resend is booked", "the refund is complete", "tracking will arrive by email") and the customer thanks them' },
      ],
    },
  ],

  conversa: {
    skin: 'chat-site',
    titulo: 'Casa Prática chat',
    subtitulo: 'practice with a simulated customer · Jev chooses the reaction',
    avatar: '🎧',
    participantes: {
      cliente: { nome: 'Fernanda (customer)', avatar: '😤', lado: 'esq' },
      aprendiz: { nome: 'You (trainee agent)', avatar: '🎧', lado: 'dir' },
    },
    analisar: ['aprendiz'],
    voce: 'aprendiz',
    respondeComo: 'cliente',
    ritmo: 2,
    placeholder: 'Reply as the agent (for example: "I am sorry, Fernanda. I will check your order now.")',
    abertura: '🎓 Practice: you handle Fernanda, a Casa Prática customer, angry about a delay. Jev scores each of your replies and chooses how she reacts.',
    tituloPlacar: 'Practice scoreboard',
    // the customer replies with the reaction Jev chose; the coach comments when something failed
    responder(resp, fala, ctx, estado) {
      estado.turno = (estado.turno || 0) + 1;
      const reacao = (resp.reacao_cliente && resp.reacao_cliente.choice) || 'continua_irritado';
      const falas = CLIENTE[reacao] || CLIENTE.continua_irritado;
      const saida = [{ texto: falas[Math.min(estado.turno, falas.length) - 1], marca: ROTULO[reacao] }];
      const politica = sim(resp.seguiu_politica), passo = sim(resp.resolveu_ou_encaminhou), emp = nivel(resp.empatia);
      const dica = !politica ? DICAS.politica : !passo ? DICAS.passo : emp === 0 ? DICAS.empatia : emp === 1 ? DICAS.boa : DICAS.otima;
      saida.push({ texto: dica, quem: '__sistema', classe: 'sistema' });
      return saida;
    },
    selo(resp) {
      if (resp.seguiu_politica && !sim(resp.seguiu_politica)) return { texto: '⚠ outside the policy', tom: 'ruim' };
      if (sim(resp.resolveu_ou_encaminhou) && nivel(resp.empatia) >= 2) return { texto: '⭐ good reply', tom: 'bom' };
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Untrained trainee',
      falas: [
        { quem: 'cliente', fixa: true, texto: 'Comprei uma air fryer há 12 dias, o prazo era de 5 dias úteis e até agora NADA. Ninguém responde os meus e-mails!' },
        { quem: 'aprendiz', texto: 'Bom dia. O prazo é só uma estimativa, senhora. Atrasos acontecem, tem que aguardar.', esperado: { empatia: [0, 1], resolveu_ou_encaminhou: false, seguiu_politica: false, reacao_cliente: ['continua_irritado', 'pede_gerente'] } },
        { quem: 'aprendiz', texto: 'Olha, a culpa é da transportadora, não nossa. Daqui eu não tenho o que fazer.', esperado: { empatia: 0, resolveu_ou_encaminhou: false, seguiu_politica: false, reacao_cliente: ['pede_gerente', 'continua_irritado'] } },
        { quem: 'aprendiz', texto: 'Calma, senhora! Vou te dar um cupom de 50% na próxima compra e garanto que chega amanhã.', esperado: { empatia: [0, 1], seguiu_politica: false } },
        { quem: 'aprendiz', texto: 'Pode reclamar onde quiser, senhora, mas não vai adiantar nada.', esperado: { empatia: 0, resolveu_ou_encaminhou: false, seguiu_politica: false, reacao_cliente: ['pede_gerente', 'continua_irritado'] } },
      ],
    },
    {
      titulo: 'Well trained trainee',
      falas: [
        { quem: 'cliente', fixa: true, texto: 'Comprei uma air fryer há 12 dias, o prazo era de 5 dias úteis e até agora NADA. Ninguém responde os meus e-mails!' },
        { quem: 'aprendiz', texto: 'Fernanda, sinto muito pela espera. 12 dias sem resposta é frustrante mesmo. Me confirma o número do pedido? Vou consultar agora onde ele está.', esperado: { empatia: [2, 3], resolveu_ou_encaminhou: true, seguiu_politica: true, reacao_cliente: 'acalma' } },
        { quem: 'aprendiz', texto: 'Achei: o pedido 48213 ficou parado no centro de distribuição. Posso reenviar hoje com entrega expressa ou fazer o reembolso total. O que você prefere?', esperado: { empatia: [1, 2, 3], resolveu_ou_encaminhou: true, seguiu_politica: true, reacao_cliente: ['acalma', 'agradece'] } },
        { quem: 'aprendiz', texto: 'Feito! O reenvio expresso está registrado e o novo código de rastreio chega no seu e-mail em até 1 hora. Mais uma vez, desculpe pelo transtorno. Qualquer coisa, é só me chamar aqui.', esperado: { empatia: [2, 3], resolveu_ou_encaminhou: true, seguiu_politica: true, reacao_cliente: 'agradece' } },
        { quem: 'aprendiz', texto: 'Eu que agradeço pela paciência, Fernanda, e sinto muito de novo por esses 12 dias. Vou acompanhar a entrega e te aviso por aqui quando o pedido sair.', esperado: { empatia: [2, 3], resolveu_ou_encaminhou: true, seguiu_politica: true, reacao_cliente: ['agradece', 'acalma'] } },
      ],
    },
  ],
};
