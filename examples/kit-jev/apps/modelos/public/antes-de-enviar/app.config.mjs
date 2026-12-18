// Before You Send — while you write the email, Jev warns you about what can go wrong.
// To adapt: replace the checks (decisions) with your company rules and the examples.
export default {
  id: 'antes-de-enviar',
  titulo: 'Before You Send',
  emoji: '✉️',
  categoria: 'imediata',
  ordem: 5,
  resumo: 'While you write, Jev warns you: a harsh tone, a missing attachment, confidential information going to the wrong list.',
  descricao: 'On every typing pause Jev re-reads the whole email and answers 6 questions at once, in under half a second. No assistant writing for you: it only points out what can become a problem before the click on "Send".',
  marcas: ['instant', 'threshold'],
  motor: 'aovivo',
  tema: { acento: '#38bdf8', acento2: '#818cf8' },

  contexto: {
    remetente: 'Paula Reis, head of operations',
    empresa: 'marketing agency with 84 people',
    regras: 'salary, dismissal, health, passwords and customer data never go to large lists or outside the company',
  },

  aovivo: {
    skin: 'email',
    janela: 'New message',
    rotulo: 'Email',
    placeholder: 'To: …\nAttachments: …\nSubject: …\n\nWrite the email here.',
    dica: 'The "To" and "Attachments" lines count too: Jev reads everything.',
    tituloChecklist: 'Checks before sending',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', papel: 'destaque', titulo: 'Verdict',
      pergunta: 'Does the email have any of these problems: (1) it mentions an attachment but the "Attachments" line says none; (2) confidential or personal information going to a large list or outside the company; (3) a harsh or offensive tone; (4) a risky promise? With no problem, send it; with one detail, revise; with a leak or an insult, do not send.',
      opcoes: [
        { id: 'pode', rotulo: 'Can send', icone: '✅', cor: '#34d399', desc: 'no relevant problem' },
        { id: 'revisar', rotulo: 'Review first', icone: '✋', cor: '#fbbf24', desc: 'there is one detail worth fixing' },
        { id: 'nao', rotulo: 'Do not send like this', icone: '⛔', cor: '#f87171', desc: 'can cause serious harm: a leak, an insult or a dangerous promise' },
      ],
    },
    {
      id: 'tom', tipo: 'score', papel: 'medidor', titulo: 'Tone',
      pergunta: 'How harsh or aggressive is the tone of this email?',
      niveis: [
        { rotulo: 'Polite', desc: 'polite and respectful' },
        { rotulo: 'dry', desc: 'too direct, but not offensive' },
        { rotulo: 'harsh', desc: 'annoyed, ironic or accusatory' },
        { rotulo: 'offensive', desc: 'attacks the person; will start a conflict' },
      ],
    },
    { id: 'anexo', tipo: 'noul', papel: 'checklist', rotulo: 'Mentions an attachment but has none', tom: 'ruim', pergunta: 'Does the text mention an attachment or file ("see attached", "I attached", "sending the spreadsheet") while the "Attachments:" line says there is none?' },
    { id: 'confidencial', tipo: 'noul', papel: 'checklist', rotulo: 'Sensitive content for too many people', tom: 'ruim', pergunta: 'Does the email carry confidential or personal information (salary, dismissal, health, password, customer data) and are the recipients a large list or people from outside the company?' },
    { id: 'promessa', tipo: 'noul', papel: 'checklist', rotulo: 'Risky promise', tom: 'ruim', pergunta: 'Does the email promise a deadline, discount, guarantee or result that looks risky for the company to deliver?' },
    { id: 'claro', tipo: 'noul', papel: 'checklist', rotulo: 'Clear request (what and by when)', tom: 'bom', pergunta: 'Is it clear what the recipient must do and by when?' },
  ],

  exemplos: [
    {
      titulo: 'Company-wide salary update',
      texto: 'Para: time-todo@agencia.com.br (84 pessoas)\nAnexos: nenhum\nAssunto: Reajuste do Pedro\n\nPessoal, o salário do Pedro passa para R$ 14.500 a partir de novembro. Ele ainda não sabe, então segredo até sexta, ok?',
    },
    {
      titulo: 'Proposal with no attachment',
      texto: 'Para: ana.costa@cliente.com.br\nAnexos: nenhum\nAssunto: Proposta revisada\n\nOi Ana, tudo bem? Segue em anexo a proposta revisada com os valores que combinamos na reunião. Se puder me dar um retorno até quinta, consigo reservar a equipe para começar dia 3.',
    },
    {
      titulo: 'Late vendor',
      texto: 'Para: atendimento@graficarapida.com.br\nAnexos: nenhum\nAssunto: Atraso de novo\n\nSinceramente, é a terceira vez. Não sei se vocês não sabem ler um pedido ou se simplesmente não ligam para os clientes. Quero o material até amanhã ou cancelo tudo.',
    },
    {
      titulo: 'All set',
      texto: 'Para: marcos@agencia.com.br\nAnexos: cronograma-campanha-v3.pdf\nAssunto: Cronograma da campanha\n\nOi Marcos! Segue em anexo o cronograma atualizado. Você consegue revisar as datas das peças de vídeo e me responder até quarta às 18h? Obrigada!',
    },
  ],
};
