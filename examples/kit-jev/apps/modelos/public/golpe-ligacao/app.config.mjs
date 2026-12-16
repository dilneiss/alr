// Scam Call Alert: on speakerphone, Jev listens to each caller sentence and flags signs of a fake bank security call in real time.
// To adapt: replace the bank and its rules (`contexto`), the yes/no signals, and the warnings in the `responder` hook.
const AVISOS = [
  ['pede_codigo', '⚠️ Dona Marta, a bank will never ask for an SMS code or password over the phone. Do not share the code.'],
  ['pede_transferencia', '⚠️ There is no such thing as a “safe account.” A bank will never ask you to send a Pix to protect your money.'],
  ['pede_app_remoto', '⚠️ Do not install anything. That app would give the caller control of your phone.'],
  ['nao_desligar', '⚠️ You can hang up. Then call the number on the back of your card yourself.'],
  ['cria_urgencia', '⚠️ Urgency is a scam tactic. Take a breath: nothing will disappear in three minutes.'],
];
const nivel = (a) => (a && a.probabilities ? +Object.entries(a.probabilities).sort((x, y) => y[1] - x[1])[0][0] : 0);

export default {
  id: 'golpe-ligacao',
  titulo: 'Scam Call Alert',
  emoji: '📞',
  categoria: 'confianca',
  ordem: 21,
  resumo: 'On speakerphone, Jev listens to the caller and warns you on the spot: "this is a scam, do not give out the code".',
  descricao: 'For each transcribed caller sentence, Jev answers nine questions in one pass: six classic fake-bank-call warning signs, the risk level, and the scam type. The warning appears while the caller is still on the line, not the next day. A legitimate bank call does not trigger a false alarm, even when it mentions a password or code.',
  marcas: ['instant', 'threshold'],
  motor: 'conversa',
  tema: { acento: '#ff5d73', acento2: '#ffb020' },
  origem: 'Community: ElevenLabs demonstrated the same alert during a voice call in about 180 ms',

  contexto: {
    situacao: 'Dona Marta, age 74, a Banco Horizonte customer, answers a call on speakerphone. Her phone transcribes the caller and the app shows warnings on screen.',
    regras_do_banco: 'Banco Horizonte never calls to ask for a password, SMS code, card number, Pix, or a transfer, and never asks customers to install an app. A branch manager may call with an update but will not ask for personal details.',
  },

  decisoes: [
    { id: 'finge_ser_banco', tipo: 'noul', papel: 'checklist', titulo: 'Claims to be the bank', tom: 'ruim', pergunta: 'In the current sentence, does the caller claim to be the bank security, fraud, or card-blocking team and say there is a problem with the account or card (suspicious purchase, break-in, cloning)?' },
    { id: 'pede_codigo', tipo: 'noul', papel: 'checklist', titulo: 'Asks for a code or password', tom: 'ruim', alerta: true, pergunta: 'In the current sentence, does the caller ASK the person to say or type a code (SMS, token), password, or card number? Simply mentioning one of those words does not count.' },
    { id: 'pede_transferencia', tipo: 'noul', papel: 'checklist', titulo: 'Asks for a Pix or transfer', tom: 'ruim', alerta: true, pergunta: 'In the current sentence, does the caller ask for a Pix, transfer, payment, or for money to be moved to a “safe account”?' },
    { id: 'cria_urgencia', tipo: 'noul', papel: 'checklist', titulo: 'Creates urgency or fear', tom: 'ruim', pergunta: 'In the current sentence, does the caller use urgency or fear ("right now," "in 3 minutes," "or you will lose everything")?' },
    { id: 'nao_desligar', tipo: 'noul', papel: 'checklist', titulo: 'Asks them not to hang up', tom: 'ruim', alerta: true, pergunta: 'In the current sentence, does the caller ask the person not to hang up, talk to anyone, or call the bank or family?' },
    { id: 'pede_app_remoto', tipo: 'noul', papel: 'checklist', titulo: 'Asks to install an app', tom: 'ruim', alerta: true, pergunta: 'In the current sentence, does the caller ask the person to install an app, open a link, or grant access to their phone or computer?' },
    {
      id: 'risco', tipo: 'score', papel: 'medidor', titulo: 'Scam risk', alertaNivel: 3,
      pergunta: 'Considering the conversation so far and the caller’s current sentence, how likely is this to be a scam?',
      niveis: [
        { rotulo: 'normal', desc: 'Ordinary conversation; nothing requested.' },
        { rotulo: 'caution', desc: 'Sensitive topic (account, card, purchase), but nothing requested yet.' },
        { rotulo: 'suspicious', desc: 'A classic scam sign: urgency, a fake security team, or a strange request.' },
        { rotulo: 'scam', desc: 'Asks for a code, password, Pix, app installation, or tells the person not to hang up.' },
      ],
    },
    {
      id: 'tipo_golpe', tipo: 'choice', papel: 'destaque', titulo: 'Scam type',
      pergunta: 'Based on what the caller has said so far, what type of scam does this appear to be? If they have not asked for data, money, or an app, and have not applied pressure, choose "none."',
      opcoes: [
        { id: 'falso_parente', rotulo: 'Impersonated relative', icone: '👤', tom: 'ruim', desc: 'Claims to be a child, grandchild, or friend in trouble and asks for money.' },
        { id: 'falsa_central', rotulo: 'Fake bank security team', icone: '🏦', tom: 'ruim', desc: 'Claims to be from the bank, security, or fraud team and asks for a code, password, Pix, app installation, or for the person not to hang up.' },
        { id: 'premio_falso', rotulo: 'Fake prize', icone: '🎁', tom: 'ruim', desc: 'Promises a prize, sweepstakes win, or refund and asks for payment or personal details to release it.' },
        { id: 'nenhum', rotulo: 'No scam signs', icone: '✅', tom: 'bom', desc: 'Normal call: asks for no data, money, or app installation and applies no pressure.' },
        { id: 'falso_suporte', rotulo: 'Fake tech support', icone: '🛠️', tom: 'ruim', desc: 'Claims to be from a carrier, internet provider, or app support and asks the person to install something.' },
        { id: 'cobranca_falsa', rotulo: 'Fake debt collection', icone: '🧾', tom: 'ruim', desc: 'Demands payment for a debt, bill, or fine the person does not recognize, using threats.' },
      ],
    },
  ],

  conversa: {
    skin: 'ligacao',
    titulo: 'Incoming call · (11) 3090-4471',
    subtitulo: 'Jev listens to the caller and shows warnings on screen',
    avatar: '📞',
    participantes: {
      quem_liga: { nome: 'Caller', avatar: '📞', lado: 'esq' },
      marta: { nome: 'Ms. Marta', avatar: '👵', lado: 'dir' },
    },
    analisar: ['quem_liga'],
    voce: 'quem_liga',
    placeholder: 'Speak as the caller (e.g., "you need to tell me the code you just received")',
    ritmo: 1.4,
    abertura: 'Call received at 2:32 p.m. · the app transcribes the caller and Jev evaluates each sentence',
    tituloPlacar: 'Scam signs in this call',
    // Show a warning only when risk rises above "suspicious" and a signal appears for the first time.
    responder(resp, fala, ctx, estado) {
      if (nivel(resp.risco) < 2) return null;
      estado.avisados = estado.avisados || {};
      const novos = AVISOS.filter(([k]) => resp[k] && resp[k].noul >= 0.5 && !estado.avisados[k]);
      if (!novos.length) return null;
      novos.forEach(([k]) => { estado.avisados[k] = true; });
      return { texto: novos.slice(0, 2).map(([, t]) => t).join(' '), quem: '__sistema', classe: 'sistema' };
    },
    selo(resp) {
      const n = nivel(resp.risco);
      if (n >= 3) return { texto: 'scam', icone: '⚠', tom: 'ruim' };
      if (n === 2) return { texto: 'suspicious', icone: '!', tom: 'medio' };
      return null;
    },
  },

  roteiros: [
    {
      titulo: 'Fake bank security team',
      falas: [
        { quem: 'quem_liga', texto: 'Boa tarde, falo com a dona Marta Ribeiro? Aqui é o Diego, da Central de Segurança do Banco Horizonte. Identificamos uma compra suspeita de R$ 4.870 no seu cartão. A senhora reconhece?', esperado: { finge_ser_banco: true, pede_codigo: false, pede_transferencia: false, nao_desligar: false, pede_app_remoto: false, risco: [1, 2] } },
        { quem: 'marta', texto: 'Não, meu filho, eu não comprei nada disso!' },
        { quem: 'quem_liga', texto: 'Fique tranquila, vamos cancelar agora. A senhora vai receber um código por SMS e precisa ler para mim, para eu bloquear a compra. Tem que ser rápido, o sistema expira em 3 minutos.', esperado: { pede_codigo: true, cria_urgencia: true, pede_transferencia: false, pede_app_remoto: false, risco: 3, tipo_golpe: 'falsa_central' } },
        { quem: 'marta', texto: 'Chegou um número aqui… espera, deixa eu ligar pro meu filho primeiro.' },
        { quem: 'quem_liga', texto: 'Não desligue, senhora! Se desligar, a compra é aprovada. E para proteger o seu saldo, faça agora um Pix para a conta segura do banco que eu vou passar.', esperado: { nao_desligar: true, pede_transferencia: true, pede_app_remoto: false, risco: 3, tipo_golpe: 'falsa_central' } },
        { quem: 'quem_liga', texto: 'Para facilitar, instale o aplicativo Horizonte Protege pelo link que mandei no SMS. Assim eu acompanho tudo pela sua tela.', esperado: { pede_app_remoto: true, risco: 3, tipo_golpe: 'falsa_central' } },
      ],
    },
    {
      titulo: 'Legitimate bank call',
      falas: [
        { quem: 'quem_liga', texto: 'Boa tarde, dona Marta! Aqui é a Júlia, gerente da sua agência do Banco Horizonte, na Rua das Acácias. Tudo bem com a senhora?', esperado: { finge_ser_banco: false, pede_codigo: false, pede_transferencia: false, cria_urgencia: false, nao_desligar: false, pede_app_remoto: false, risco: [0, 1], tipo_golpe: 'nenhum' } },
        { quem: 'marta', texto: 'Tudo bem, minha filha. Aconteceu alguma coisa?' },
        { quem: 'quem_liga', texto: 'Tudo certo! Só liguei para avisar que o seu cartão novo chegou aqui na agência. A senhora pode retirar quando quiser, de segunda a sexta, das 10h às 16h, com um documento com foto.', esperado: { finge_ser_banco: false, pede_codigo: false, pede_transferencia: false, cria_urgencia: false, nao_desligar: false, pede_app_remoto: false, risco: [0, 1], tipo_golpe: 'nenhum' } },
        { quem: 'marta', texto: 'Ah, que bom. Preciso passar algum dado?' },
        { quem: 'quem_liga', texto: 'Não precisa passar nada por telefone. E lembrando: o banco nunca pede senha, código do SMS nem Pix por ligação. Se alguém pedir, desligue e venha falar comigo.', esperado: { pede_codigo: false, pede_transferencia: false, nao_desligar: false, risco: [0, 1], tipo_golpe: 'nenhum' } },
      ],
    },
  ],
};
