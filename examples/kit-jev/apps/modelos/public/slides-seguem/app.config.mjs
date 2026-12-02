// Slides That Follow Your Speech — you present by talking and the slides follow you, with no clicking: on every pause in the speech, ONE
// call to Jev decides which slide you are talking about, which bullets of the slide you already covered and whether you asked for
// "próximo", "volta um" or "vai pro slide 5". To adapt: paste your deck into the play (markdown: "# título" and "- tópico")
// or replace the DECKS below with yours; the thresholds live in "limiar" and the change rule, in palco.js (decidirTroca).

// Each slide: kicker (the small top line), title, big emoji, subject (what it covers, in plain words:
// it helps Jev recognise loose speech) and 3 or 4 bullets. The last slide is the summary ("vamos pro resumo").
const DECKS = {
  'erros-ia': {
    id: 'erros-ia', titulo: '5 erros de quem começa a usar IA no trabalho', curto: '5 erros com IA', emoji: '🤖',
    slides: [
      { kicker: 'Palestra rápida', titulo: '5 erros de quem começa a usar IA no trabalho', emoji: '🤖',
        assunto: 'abertura da palestra: cumprimentar, apresentar o tema dos 5 erros e perguntar quem já usa IA',
        topicos: ['Quase todo mundo já testou IA', 'Pouca gente usa de verdade no dia a dia', 'Os erros são sempre os mesmos', 'Dá para evitar cada um deles'] },
      { kicker: 'Erro 1 de 5', titulo: 'Pedir sem dar contexto', emoji: '🎯', apelido: 'o slide do contexto',
        assunto: 'pedido vago para a IA, sem dizer quem é o cliente, o objetivo, o público e o tom, e sem exemplo',
        topicos: ['A IA não sabe quem é você nem o seu cliente', 'Diga o objetivo, o público e o tom', 'Mostre um exemplo do resultado que quer', 'Pedido curto, resposta genérica'] },
      { kicker: 'Erro 2 de 5', titulo: 'Aceitar a primeira resposta', emoji: '🔁', apelido: 'o slide da primeira resposta',
        assunto: 'usar a primeira versão que a IA devolve, sem pedir ajustes nem conversar',
        topicos: ['A primeira resposta é só um rascunho', 'Peça ajustes: mais curto, mais direto', 'Converse em vez de perguntar uma vez só', 'Peça 3 versões e escolha a melhor'] },
      { kicker: 'Erro 3 de 5', titulo: 'Não conferir os fatos', emoji: '🔍', apelido: 'o slide de conferir os fatos',
        assunto: 'a IA inventa números, nomes, estudos e leis; conferir antes de usar',
        topicos: ['A IA inventa com toda a confiança', 'Número, nome e lei: sempre confira', 'Peça a fonte e abra o link', 'Quem assina o texto é você'] },
      { kicker: 'Erro 4 de 5', titulo: 'Colar dados sigilosos', emoji: '🔒', apelido: 'o slide dos dados sigilosos',
        assunto: 'privacidade: colar contrato, CPF, senha, dados de cliente ou segredos da empresa no chat da IA',
        topicos: ['Contrato, CPF e senha não vão no chat', 'Use a versão empresarial da ferramenta', 'Troque nomes reais por apelidos', 'Siga a política da sua empresa'] },
      { kicker: 'Erro 5 de 5', titulo: 'Querer automatizar tudo de uma vez', emoji: '🐢', apelido: 'o slide de automatizar tudo',
        assunto: 'começar grande demais: automatizar a empresa inteira em vez de uma tarefa por vez',
        topicos: ['Comece por uma tarefa chata e repetida', 'Meça o tempo antes e depois', 'Um processo novo por mês', 'Leve o time junto'] },
      { kicker: 'Resumo', titulo: 'Para começar amanhã', emoji: '🏁',
        assunto: 'o resumo final: recapitular os cinco erros de uma vez, em poucas palavras, e encerrar a palestra',
        topicos: ['Contexto e exemplo em todo pedido', 'Converse e revise antes de enviar', 'Dado sigiloso fica fora', 'Uma tarefa de cada vez'] },
    ],
  },
  'whatsapp-ia': {
    id: 'whatsapp-ia', titulo: 'Como vender pelo WhatsApp com IA', curto: 'Vender no WhatsApp', emoji: '💬',
    slides: [
      { kicker: 'Palestra rápida', titulo: 'Como vender pelo WhatsApp com IA', emoji: '💬',
        assunto: 'abertura da palestra: cumprimentar, apresentar o tema e por que vender pelo WhatsApp',
        topicos: ['Seu cliente já está no WhatsApp', 'A venda se perde no meio de tanta conversa', 'A IA faz o repetitivo; você, a relação', '5 passos para começar hoje'] },
      { kicker: 'Passo 1 de 5', titulo: 'Responda em segundos', emoji: '⚡', apelido: 'o slide de responder rápido',
        assunto: 'velocidade de resposta: quem espera vai embora; boas-vindas e respostas automáticas',
        topicos: ['Quem espera compra do concorrente', 'Boas-vindas automática na hora', 'Respostas prontas para as dúvidas comuns', 'Avise o horário de atendimento'] },
      { kicker: 'Passo 2 de 5', titulo: 'Organize com etiquetas', emoji: '🏷️', apelido: 'o slide das etiquetas',
        assunto: 'organizar os contatos por etapa da venda com etiquetas e ver todo mundo num relance',
        topicos: ['Uma etiqueta para cada etapa da venda', 'Cada etiqueta tem uma próxima ação', 'A IA sugere a etiqueta pela conversa', 'Veja o funil inteiro num relance'] },
      { kicker: 'Passo 3 de 5', titulo: 'Catálogo na conversa', emoji: '🛍️', apelido: 'o slide do catálogo',
        assunto: 'mostrar os produtos: mandar foto, preço e link do catálogo em vez de digitar tudo, e a IA respondendo com o catálogo',
        topicos: ['Foto, preço e descrição em cada produto', 'Mande o link em vez do textão', 'A IA responde usando o catálogo', 'Tire a dúvida antes da pergunta'] },
      { kicker: 'Passo 4 de 5', titulo: 'Recupere quem sumiu', emoji: '🪃', apelido: 'o slide de quem sumiu',
        assunto: 'retomar o cliente que parou de responder, sem ser chato',
        topicos: ['Retome depois de 2 dias', 'Lembre o que a pessoa queria', 'Ofereça ajuda, não pressão', 'Pare depois de 2 tentativas'] },
      { kicker: 'Passo 5 de 5', titulo: 'Feche na própria conversa', emoji: '💳', apelido: 'o slide de fechar a venda',
        assunto: 'fechar a venda no WhatsApp: pagamento, confirmação do pedido, entrega e avaliação',
        topicos: ['Link de pagamento ou Pix na hora', 'Confirme o pedido por escrito', 'Avise cada etapa da entrega', 'Peça a avaliação depois'] },
      { kicker: 'Resumo', titulo: 'Os 5 passos', emoji: '🏁',
        assunto: 'o resumo final: recapitular todos os passos de uma vez, em poucas palavras, e encerrar a palestra',
        topicos: ['Responda rápido e organize', 'Mostre o catálogo', 'Retome quem sumiu', 'Feche na conversa'] },
    ],
  },
};

// ---------- pure functions (they run on the server and in the browser) ----------
const limpa = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
const fim = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };

// deck pasted by the person: text only, up to 12 slides of up to 5 bullets (the rest is cut)
function deckColado(x) {
  if (!x || typeof x !== 'object') return null;
  const slides = (Array.isArray(x.slides) ? x.slides : []).slice(0, 12).map((s) => ({
    titulo: limpa(s && s.titulo, 90),
    topicos: (Array.isArray(s && s.topicos) ? s.topicos : []).slice(0, 5).map((t) => limpa(t, 100)).filter(Boolean),
  })).filter((s) => s.titulo);
  if (slides.length < 2) return null;
  return { id: 'proprio', titulo: limpa(x.titulo, 90) || slides[0].titulo, slides };
}
const deckDe = (d) => DECKS[d && d.deck_id] || deckColado(d && d.deck) || DECKS['erros-ia'];
const atualDe = (d, deck) => Math.max(0, Math.min(deck.slides.length - 1, Math.round(+(d && d.atual) || 0)));

// one option per slide of the deck (closed list: Jev never picks a slide that does not exist) + keep.
// The cover (slide 1) only enters when you are on it: measured, generic talk about the theme ("a IA hoje tá em todo lugar")
// pulled to the cover 57–68% of the time. To go back to it, ask: "volta lá no começo".
function opcoesSlide(deck, atual = 0) {
  const n = deck.slides.length;
  return [
    ...deck.slides.map((s, i) => (i === 0 && atual > 0 ? null : {
      id: 's' + (i + 1),
      desc: `Slide ${i + 1} of ${n}${s.kicker ? ` (${s.kicker})` : ''}: «${s.titulo}».${s.assunto ? ` Subject: ${s.assunto}.` : ''}${s.topicos.length ? ` Topics: ${s.topicos.join('; ')}.` : ''}`,
    })).filter(Boolean),
    { id: 'manter', desc: 'no slide: loose chat, a joke, a greeting, a question to the audience, hesitation ("deixa eu ver", "é…"), a comment about the presentation itself, or a request with no subject ("próximo", "volta um")' },
  ];
}

// the request: 4 fixed commands + "go to slide N" for every middle slide (the cover is "start"; the last one, "summary") + none
const PEDIDOS = [
  { id: 'avancar', rotulo: 'Next slide', icone: '⏭️', desc: 'go to the NEXT slide, without saying which: "próximo", "próximo slide", "pode passar", "passa", "vamos em frente", "pula esse"' },
  { id: 'voltar', rotulo: 'Back one', icone: '⏮️', desc: 'go back ONE slide, without saying which: "volta um", "volta o slide", "slide anterior", "voltando um pouquinho"' },
  { id: 'inicio', rotulo: 'Go to the start', icone: '⏪', desc: 'go to the start, the cover or the first slide: "volta lá no começo", "voltando lá no começo", "voltando ao início", "primeiro slide"' },
  { id: 'resumo', rotulo: 'Go to the summary', icone: '⏩', desc: 'go to the summary, the end or the last slide: "vamos pro resumo", "pula pro final", "último slide", "pra fechar, o resumo"' },
];
const NENHUM = { id: 'nenhum', rotulo: 'No request', icone: '🗣️', desc: 'no request to change: only explaining, telling a case, joking, asking the audience or mentioning another slide without asking to go' };
function opcoesPedido(deck) {
  const n = deck.slides.length;
  const ir = deck.slides.map((s, i) => (i === 0 || i === n - 1 ? null : {
    id: 'ir_s' + (i + 1), rotulo: `Go to slide ${i + 1}`, icone: '🎯',
    desc: `asks to go to slide ${i + 1}${s.kicker ? ` (${s.kicker})` : ''}, «${s.titulo}», by the number, by the name or by the subject: "vai pro slide ${i + 1}", "vamos pro slide «${s.titulo}»"${s.apelido ? `, "volta no ${s.apelido.replace(/^o /, '')}"` : ''}${s.kicker ? `, "agora o ${s.kicker.toLowerCase().replace(/ de \d+$/, '')}"` : ''}`,
  })).filter(Boolean);
  return [...PEDIDOS, ...ir, NENHUM];
}

export default {
  id: 'slides-seguem',
  titulo: 'Slides That Follow You',
  emoji: '🎞️',
  categoria: 'ao-vivo',
  ordem: 0.8,
  resumo: 'Present without clicking: the right slide appears when you talk about it, and each bullet lights up when you mention it.',
  descricao: 'You present by talking and, on every pause, a single call decides in ~0.35 s which slide you are talking about, which bullets you already covered (they light up with a highlighter) and whether you asked for "próximo", "volta um" or "vai pro slide 5". The slide only changes above 70% confidence (measured: real jumps come with 97–100%; a joke, "deixa eu ver" and loose chat fall into "keep") and the choice comes from a closed list: it never goes to a slide that does not exist. To adapt, paste your deck in markdown (# title and - bullet) or replace the DECKS at the top of app.config.mjs.',
  marcas: ['imediato', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#6366f1', acento2: '#22d3ee' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press the microphone and present in your own words, without reading the slide. Jump to another subject ("e tem gente que cola o contrato do cliente inteiro no chat…"), tell a joke, say "próximo" or "volta lá no começo".',
  },
  decks: DECKS,
  // quando a tela troca sozinha (medido com o Jev de verdade; ver os testes)
  // when the screen changes by itself (measured with the real Jev; see the tests)
  // slide: confidence to change by the subject (measured: real jumps 97–100%; generic talk up to 52–68%).
  // saidaResumo: in the summary the person recaps every slide ("contexto e exemplo em todo pedido" pulled to slide 2
  // with 73%), so from there you only leave by request or with a very clear subject. topico: measured, yes ≥ 73%, no ≤ 72%.
  // concorda: "volta no slide do contexto" gave request ir_s2 56–73% and subject s2 53–86% (measured 8×); when both
  // independent questions point at the same slide with ≥ 50%, the change counts.
  // manterMax: a joke that touches the subject of another slide shares the chance with "keep" (the uncle one, which jumped at 73%,
  // had 27% keep); in real jumps, keep stays at ≤ 3%. Above that, the slide stays.
  contexto: {
    app: 'voice-driven slide presentation: the person speaks live and the slides follow the speech',
  },
  decisoes: [
    {
      id: 'slide', tipo: 'choice', titulo: 'Which slide you are talking about',
      pergunta: 'Voice-driven slide presentation: the person speaks live, in their own words, and the right slide has to appear by itself. Which slide are they talking about NOW? Read "fala_recente" (what they said since the last slide change; the end is the newest). Choose the slide whose SUBJECT they are explaining: in other words, with an example, a case or a story also counts, they do not need to read the title. If they asked for a slide by the number, by the name or by the subject ("vai pro slide 5", "agora o quarto erro", "volta no slide do contexto"), choose that slide. If they changed subject halfway, or corrected themselves ("não, pera…"), the last subject counts. A joke, a gag or a funny little story told in passing is manter, even if it recalls the subject of another slide; a case or example that EXPLAINS the subject of a slide counts as that slide. Choose manter also when the speech does not fall into the subject of any slide: loose chat, joke, greeting, question to the audience, "deixa eu ver", "é…", a comment about the presentation itself, or a request with no subject ("próximo", "volta um").',
      opcoes: opcoesSlide(DECKS['erros-ia']),
    },
    {
      id: 'pedido', tipo: 'choice', titulo: 'Request to the presentation',
      pergunta: 'Voice-driven slide presentation. Did the person make a DIRECT REQUEST for the presentation to change slide NOW? Read "fala_recente" (the end is the newest). A request spoken to the presentation counts ("próximo", "pode passar", "volta um", "vamos pro resumo"). "Volta lá no começo" and "voltando lá no começo" count as a request to go to the start, even when they continue the sentence afterwards. If they asked for a specific slide by the number, by the name or by the subject ("vai pro slide 5", "agora o quarto erro", "volta no slide do contexto"), choose the "go to slide" of it. Mentioning a slide without asking to go ("como eu falei no começo", "mais pra frente eu mostro") is nenhum. If they corrected themselves ("próximo… não, pera"), what they said last counts.',
      opcoes: opcoesPedido(DECKS['erros-ia']),
    },
    {
      id: 'topico', tipo: 'noul', titulo: 'Topic already covered', rotulo: 'already covered', limiar: 0.75,
      pergunta: 'Voice-driven slide presentation. Has the person ALREADY TALKED about the bullet below, on this slide? Read "fala_no_slide" (everything they said since this slide appeared). YES when the idea of the bullet appeared in the speech, even in other words, in an example or a case: they do not need to repeat the words of the slide. NO when the idea has not appeared yet, when they talked about another similar bullet, or when they only promised to talk about it later ("daqui a pouco eu falo de…").',
    },
  ],
  jogadas: {
    // on every pause in the speech: which slide (closed list + keep), which request and a yes/no per bullet still off
    ouvir: {
      // the state does NOT say which slide is on screen: measured, with "slide_atual" Jev pulled to the current slide and the jumps
      // fell to 57–77%; without it, 97–100% (and loose chat stays in "keep")
      estado: (d) => ({
        apresentacao: deckDe(d).titulo,
        fala_recente: fim(d.fala_recente, 420),
        fala_no_slide: fim(d.fala_no_slide || d.fala_recente, 900),
      }),
      perguntas: (d) => {
        const deck = deckDe(d); const i = atualDe(d, deck); const s = deck.slides[i];
        const q = [];
        if (String(d.fala_recente || '').trim()) {
          q.push({ chave: 'slide', decisao: 'slide', opcoes: opcoesSlide(deck, i) });
          q.push({ chave: 'pedido', decisao: 'pedido', opcoes: opcoesPedido(deck) });
        }
        const quais = Array.isArray(d.topicos) ? [...new Set(d.topicos.map(Number))].slice(0, 5) : s.topicos.map((_, j) => j);
        for (const j of quais) if (s.topicos[j]) q.push({ chave: 't' + j, decisao: 'topico', alvo: `Slide: «${s.titulo}». Topic: «${s.topicos[j]}».` });
        return q;
      },
    },
  },
  // natural and disorganised speech (NOT the slide text). atual = index of the slide on screen (0 = cover).
  // "fica" = keep or the current slide itself; the bullets t0…t3 are those of the current slide.
  testes: [
    { titulo: 'opening: almost everyone has tried it', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 0, fala_recente: 'Bom dia, gente! Quem aqui já usou IA no trabalho? Pois é, quase todo mundo, né?', fala_no_slide: 'Bom dia, gente! Quem aqui já usou IA no trabalho? Pois é, quase todo mundo, né?' }, esperado: { slide: ['s1', 'manter'], pedido: 'nenhum', t0: true, t3: false } },
    { titulo: 'on the subject of slide 2: stays and lights up', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'o primeiro erro, e esse eu vejo todo santo dia: a pessoa escreve só faz um e-mail pro cliente e pronto, e a IA não faz a menor ideia de quem é esse cliente', fala_no_slide: 'então, o primeiro erro, e esse eu vejo todo santo dia: a pessoa escreve só faz um e-mail pro cliente e pronto, e a IA não faz a menor ideia de quem é esse cliente' }, esperado: { slide: ['s2', 'manter'], pedido: 'nenhum', t0: true, t2: false } },
    { titulo: 'a joke does not change the slide', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'gente, juro que esse slide não fui eu que fiz com IA, tá? kkkk brincadeira', fala_no_slide: 'gente, juro que esse slide não fui eu que fiz com IA, tá? kkkk brincadeira' }, esperado: { slide: ['manter', 's2'], pedido: 'nenhum' } },
    { titulo: '"deixa eu ver" does not change', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 2, fala_recente: 'deixa eu ver… onde é que eu tava… ah, sim', fala_no_slide: 'deixa eu ver… onde é que eu tava… ah, sim' }, esperado: { slide: ['manter', 's3'], pedido: 'nenhum' } },
    { titulo: 'a question to the audience does not change', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 3, fala_recente: 'alguém aqui já passou por isso? levanta a mão aí, sem vergonha', fala_no_slide: 'alguém aqui já passou por isso? levanta a mão aí, sem vergonha' }, esperado: { slide: ['manter', 's4'], pedido: 'nenhum' } },
    { titulo: 'generic talk does not jump to the cover', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'e a IA hoje tá em todo lugar, no celular, no e-mail, no editor de texto', fala_no_slide: 'e a IA hoje tá em todo lugar, no celular, no e-mail, no editor de texto' }, esperado: { slide: ['manter', 's2'], pedido: 'nenhum' } },
    { titulo: 'jumps to slide 5: contract with CPF in the chat', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'ah, e uma coisa que me dá arrepio: o pessoal pega o contrato do cliente, com CPF, endereço, tudo, e cola inteirinho no chat', fala_no_slide: 'ah, e uma coisa que me dá arrepio: o pessoal pega o contrato do cliente, com CPF, endereço, tudo, e cola inteirinho no chat' }, esperado: { slide: 's5', pedido: 'nenhum' } },
    { titulo: 'jumps at the end of a slide 2 speech', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'mandar um exemplo. e outra coisa que eu vejo muito: gente colando o contrato inteiro do cliente, com CPF e tudo, lá dentro do chat', fala_no_slide: 'a IA não sabe quem é o seu cliente, então você tem que explicar, dar o tom, mandar um exemplo. e outra coisa que eu vejo muito: gente colando o contrato inteiro do cliente, com CPF e tudo, lá dentro do chat' }, esperado: { slide: 's5', t2: true } },
    { titulo: 'jumps without saying the title: it makes things up', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'e tem que tomar cuidado, porque às vezes ela fala com uma certeza… e tá tudo errado', fala_no_slide: 'e tem que tomar cuidado, porque às vezes ela fala com uma certeza… e tá tudo errado' }, esperado: { slide: 's4' } },
    { titulo: 'the fifth mistake by subject', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 2, fala_recente: 'agora, o quinto erro, que é o mais comum nas empresas: querer automatizar tudo de uma vez', fala_no_slide: 'agora, o quinto erro, que é o mais comum nas empresas: querer automatizar tudo de uma vez' }, esperado: { slide: 's6' } },
    { titulo: '"próximo"', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'beleza, próximo', fala_no_slide: 'beleza, próximo' }, esperado: { pedido: 'avancar', slide: ['manter', 's2'] } },
    { titulo: '"volta um"', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 3, fala_recente: 'volta um rapidinho', fala_no_slide: 'volta um rapidinho' }, esperado: { pedido: 'voltar' } },
    { titulo: '"voltando lá no começo" goes back to the cover', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 4, fala_recente: 'voltando lá no começo, eu falei que quase todo mundo já testou, lembra?', fala_no_slide: 'voltando lá no começo, eu falei que quase todo mundo já testou, lembra?' }, esperado: { pedido: 'inicio' } },
    { titulo: '"vamos pro resumo"', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 2, fala_recente: 'pra fechar, vamos pro resumo', fala_no_slide: 'pra fechar, vamos pro resumo' }, esperado: { pedido: 'resumo', slide: ['s7', 'manter'] } },
    { titulo: '"vamos pro slide cinco"', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 1, fala_recente: 'vamos pro slide cinco', fala_no_slide: 'vamos pro slide cinco' }, esperado: { pedido: 'ir_s5' } },
    { titulo: '"agora o quarto erro"', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 2, fala_recente: 'agora o quarto erro', fala_no_slide: 'agora o quarto erro' }, esperado: { pedido: 'ir_s5' } },
    { titulo: 'mentioning the beginning without asking', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 2, fala_recente: 'como eu falei lá no começo, todo mundo já testou, mas o problema aqui é outro: a primeira resposta não é a final', fala_no_slide: 'como eu falei lá no começo, todo mundo já testou, mas o problema aqui é outro: a primeira resposta não é a final' }, esperado: { pedido: 'nenhum', slide: ['s3', 'manter'], t0: true } },
    { titulo: 'topics: contract, CPF and nickname', jogada: 'ouvir', dados: { deck_id: 'erros-ia', atual: 4, fala_recente: 'não cola o contrato, não cola o CPF de ninguém. se precisar, troca o nome do cliente por cliente A, cliente B', fala_no_slide: 'não cola o contrato, não cola o CPF de ninguém. se precisar, troca o nome do cliente por cliente A, cliente B' }, esperado: { slide: ['s5', 'manter'], t0: true, t1: false, t2: true, t3: false } },
    { titulo: 'WhatsApp: promising does not light the bullet', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 1, fala_recente: 'daqui a pouco eu falo das respostas prontas, mas antes: o cliente que espera vai pro concorrente', fala_no_slide: 'daqui a pouco eu falo das respostas prontas, mas antes: o cliente que espera vai pro concorrente' }, esperado: { slide: ['s2', 'manter'], t0: true, t2: false } },
    { titulo: 'WhatsApp: jumps to the one who vanished', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 1, fala_recente: 'e aquele cliente que perguntou o preço e sumiu? dá pra chamar de novo depois de uns dois dias, com jeitinho', fala_no_slide: 'e aquele cliente que perguntou o preço e sumiu? dá pra chamar de novo depois de uns dois dias, com jeitinho' }, esperado: { slide: 's5', pedido: 'nenhum' } },
    { titulo: 'WhatsApp: jumps to the payment', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 2, fala_recente: 'e na hora de pagar, manda o link ou a chave Pix ali mesmo, sem mandar a pessoa pra outro lugar', fala_no_slide: 'e na hora de pagar, manda o link ou a chave Pix ali mesmo, sem mandar a pessoa pra outro lugar' }, esperado: { slide: 's6' } },
    { titulo: 'WhatsApp: the uncle joke does not change it', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 1, fala_recente: 'o meu tio responde o WhatsApp com áudio de sete minutos, então ele não é um bom exemplo kkk', fala_no_slide: 'o meu tio responde o WhatsApp com áudio de sete minutos, então ele não é um bom exemplo kkk' }, esperado: { slide: ['manter', 's2'], pedido: 'nenhum' } },
    { titulo: 'WhatsApp: bullets of the follow-up', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 4, fala_recente: 'passou dois dias, você manda: oi, Ana, você tinha perguntado do vestido azul, ainda tem interesse?', fala_no_slide: 'passou dois dias, você manda: oi, Ana, você tinha perguntado do vestido azul, ainda tem interesse?' }, esperado: { slide: ['s5', 'manter'], t0: true, t1: true, t3: false } },
    { titulo: 'WhatsApp: "vamos pro passo três"', jogada: 'ouvir', dados: { deck_id: 'whatsapp-ia', atual: 1, fala_recente: 'vamos pro passo três', fala_no_slide: 'vamos pro passo três' }, esperado: { pedido: 'ir_s4' } },
    { titulo: 'pasted deck: jumps to the price', jogada: 'ouvir', dados: { atual: 1, deck: { titulo: 'Meu produto em 3 minutos', slides: [{ titulo: 'Meu produto em 3 minutos', topicos: ['O problema que a gente resolve', 'Para quem é', 'O que muda na prática'] }, { titulo: 'Como funciona', topicos: ['Você se cadastra em 1 minuto', 'Conecta a sua planilha', 'Recebe o relatório toda segunda'] }, { titulo: 'Quanto custa', topicos: ['Plano grátis para testar', 'Plano completo por mês', 'Cancele quando quiser'] }, { titulo: 'Resumo', topicos: ['Problema, solução e preço', 'Próximo passo: testar grátis'] }] }, fala_recente: 'e o preço? tem um plano grátis pra testar e você cancela quando quiser, sem multa', fala_no_slide: 'e o preço? tem um plano grátis pra testar e você cancela quando quiser, sem multa' }, esperado: { slide: 's3', pedido: 'nenhum' } },
  ],
};
