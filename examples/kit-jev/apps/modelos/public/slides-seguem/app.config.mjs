// Slides That Follow Your Speech — present by talking and the slides follow without clicks. During each pause, ONE
// call to Jev decides which slide you mean, which bullets you covered, and whether you asked for
// "next", "back one" or "go to slide 5". To adapt: paste your deck into the playground (Markdown: "# title" and "- bullet")
// or replace the DECKS below; thresholds are in "limiar" and the change rule is in palco.js (decidirTroca).

// Each slide has a kicker (small top line), title, large emoji, subject (what it covers, in plain words
// that help Jev understand natural speech) and 3 or 4 bullets. The last slide is the summary ("go to the summary").
const DECKS = {
  'erros-ia': {
    id: 'erros-ia', titulo: '5 mistakes people make when starting to use AI at work', curto: '5 AI mistakes', emoji: '🤖',
    slides: [
      { kicker: 'Quick talk', titulo: '5 mistakes people make when starting to use AI at work', emoji: '🤖',
        assunto: 'opening the talk: greet the audience, introduce the five mistakes and ask who already uses AI',
        topicos: ['Almost everyone has tried AI', 'Few people use it every day', 'The same mistakes keep happening', 'Each one can be avoided'] },
      { kicker: 'Mistake 1 of 5', titulo: 'Asking without context', emoji: '🎯', apelido: 'the context slide',
        assunto: 'a vague AI request without the client, goal, audience, tone or an example',
        topicos: ['AI does not know you or your client', 'State the goal, audience and tone', 'Show an example of the result you want', 'Short request, generic answer'] },
      { kicker: 'Mistake 2 of 5', titulo: 'Accepting the first answer', emoji: '🔁', apelido: 'the first answer slide',
        assunto: 'using the first version from AI without asking for changes or continuing the conversation',
        topicos: ['The first answer is only a draft', 'Ask for changes: shorter, more direct', 'Have a conversation instead of asking once', 'Ask for 3 versions and choose the best'] },
      { kicker: 'Mistake 3 of 5', titulo: 'Not checking the facts', emoji: '🔍', apelido: 'the fact-checking slide',
        assunto: 'AI invents numbers, names, studies and laws; check before using them',
        topicos: ['AI can make things up confidently', 'Always check numbers, names and laws', 'Ask for the source and open the link', 'You sign your name to the text'] },
      { kicker: 'Mistake 4 of 5', titulo: 'Pasting confidential data', emoji: '🔒', apelido: 'the confidential data slide',
        assunto: 'privacy: pasting a contract, national ID, password, customer data or company secrets into an AI chat',
        topicos: ['Keep contracts, IDs and passwords out of chat', 'Use the enterprise version of the tool', 'Replace real names with aliases', 'Follow your company policy'] },
      { kicker: 'Mistake 5 of 5', titulo: 'Trying to automate everything at once', emoji: '🐢', apelido: 'the automate everything slide',
        assunto: 'starting too big: automating the entire company instead of one task at a time',
        topicos: ['Start with one boring, repetitive task', 'Measure the time before and after', 'Add one new process per month', 'Bring the team along'] },
      { kicker: 'Summary', titulo: 'Start tomorrow', emoji: '🏁',
        assunto: 'the final summary: recap all five mistakes briefly and close the talk',
        topicos: ['Add context and examples to every request', 'Discuss and review before sending', 'Keep confidential data out', 'One task at a time'] },
    ],
  },
  'whatsapp-ia': {
    id: 'whatsapp-ia', titulo: 'How to sell on WhatsApp with AI', curto: 'Selling on WhatsApp', emoji: '💬',
    slides: [
      { kicker: 'Quick talk', titulo: 'How to sell on WhatsApp with AI', emoji: '💬',
        assunto: 'opening the talk: greet the audience, introduce the topic and explain why to sell on WhatsApp',
        topicos: ['Your customer is already on WhatsApp', 'Sales get lost in all the conversations', 'AI handles repetition; you build relationships', '5 steps to get started today'] },
      { kicker: 'Step 1 of 5', titulo: 'Reply in seconds', emoji: '⚡', apelido: 'the quick replies slide',
        assunto: 'response speed: people who wait leave; welcome messages and automatic replies',
        topicos: ['People who wait buy from competitors', 'An instant automated welcome', 'Ready answers for common questions', 'Share your support hours'] },
      { kicker: 'Step 2 of 5', titulo: 'Organize with labels', emoji: '🏷️', apelido: 'the labels slide',
        assunto: 'organize contacts by sales stage with labels and see everyone at a glance',
        topicos: ['One label for each sales stage', 'Each label has a next action', 'AI suggests a label from the conversation', 'See the whole pipeline at a glance'] },
      { kicker: 'Step 3 of 5', titulo: 'Catalog in the conversation', emoji: '🛍️', apelido: 'the catalog slide',
        assunto: 'show products with a photo, price and catalog link instead of typing everything, and let AI answer from the catalog',
        topicos: ['Photo, price and description for each product', 'Send a link instead of a long message', 'AI answers using the catalog', 'Answer questions before they are asked'] },
      { kicker: 'Step 4 of 5', titulo: 'Reconnect with people who went quiet', emoji: '🪃', apelido: 'the follow-up slide',
        assunto: 'follow up with a customer who stopped replying without being pushy',
        topicos: ['Follow up after 2 days', 'Remember what they wanted', 'Offer help, not pressure', 'Stop after 2 attempts'] },
      { kicker: 'Step 5 of 5', titulo: 'Close the sale in the conversation', emoji: '💳', apelido: 'the close the sale slide',
        assunto: 'close the sale on WhatsApp: payment, order confirmation, delivery and review',
        topicos: ['Send a payment link or Pix right away', 'Confirm the order in writing', 'Share each delivery update', 'Ask for a review afterward'] },
      { kicker: 'Summary', titulo: 'The 5 steps', emoji: '🏁',
        assunto: 'the final summary: briefly recap all the steps and close the talk',
        topicos: ['Reply quickly and stay organized', 'Show the catalog', 'Follow up with people who went quiet', 'Close the sale in chat'] },
    ],
  },
};

// ---------- pure functions (they run on the server and in the browser) ----------
const limpa = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
const fim = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? '…' + s.slice(-n) : s; };

// Deck pasted by the user: text only, up to 12 slides with up to 5 bullets each (excess is trimmed).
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

// One option per slide (closed list: Jev never picks a slide that does not exist), plus keep.
// The cover (slide 1) is selected only when you are on it: generic topic talk ("AI is everywhere today")
// matched the cover 57–68% of the time. To return to it, ask to go back to the beginning.
function opcoesSlide(deck, atual = 0) {
  const n = deck.slides.length;
  return [
    ...deck.slides.map((s, i) => (i === 0 && atual > 0 ? null : {
      id: 's' + (i + 1),
      desc: `Slide ${i + 1} of ${n}${s.kicker ? ` (${s.kicker})` : ''}: «${s.titulo}».${s.assunto ? ` Subject: ${s.assunto}.` : ''}${s.topicos.length ? ` Topics: ${s.topicos.join('; ')}.` : ''}`,
    })).filter(Boolean),
    { id: 'manter', desc: 'no slide: loose chat, a joke, a greeting, a question to the audience, hesitation ("let me see", "uh..."), a comment about the presentation itself, or a request with no subject ("next", "go back one")' },
  ];
}

// The request: 4 fixed commands + "go to slide N" for each middle slide (the cover is "start"; the last is "summary") + none
const PEDIDOS = [
  { id: 'avancar', rotulo: 'Next slide', icone: '⏭️', desc: 'go to the NEXT slide without specifying which one: "next", "next slide", "move on", "skip this one"' },
  { id: 'voltar', rotulo: 'Back one', icone: '⏮️', desc: 'go back ONE slide without specifying which one: "back one", "go back a slide", "previous slide"' },
  { id: 'inicio', rotulo: 'Go to the start', icone: '⏪', desc: 'go to the start, cover or first slide: "go back to the beginning", "back to the beginning", "return to the start", "first slide"' },
  { id: 'resumo', rotulo: 'Go to the summary', icone: '⏩', desc: 'go to the summary, end or last slide: "go to the summary", "skip to the end", "last slide", "to wrap up, the summary"' },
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
  descricao: 'You present by talking and, on every pause, a single call decides in ~0.35 s which slide you are talking about, which bullets you already covered (they light up with a highlighter) and whether you asked for "next", "go back one" or "go to slide 5". The slide only changes above 70% confidence (measured: real jumps come with 97–100%; a joke, "let me see" and loose chat fall into "keep") and the choice comes from a closed list: it never goes to a slide that does not exist. To adapt, paste your deck in markdown (# title and - bullet) or replace the DECKS at the top of app.config.mjs.',
  marcas: ['instant', 'closed list', 'threshold'],
  motor: 'palco',
  tema: { acento: '#6366f1', acento2: '#22d3ee' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
      comoTestar: 'Press the microphone and present in your own words without reading the slide. Jump to another subject, tell a joke, say "next" or "go back to the beginning".',
  },
  decks: DECKS,
  // Thresholds measured with Jev (see the notes below and the tests).
  limiar: { slide: 0.7, saidaResumo: 0.9, pedido: 0.6, concorda: 0.5, topico: 0.73, manterMax: 0.03, minimoPalavras: 5 },
// When the screen changes automatically (measured with Jev; see the tests).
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
      id: 'slide', tipo: 'choice', titulo: 'Which slide are you talking about?',
      pergunta: 'Voice-driven slide presentation: the person speaks live in their own words, and the right slide should appear automatically. Which slide are they talking about NOW? Read "fala_recente" (what they said since the last slide change; the end is the newest). Choose the slide whose SUBJECT they explain: examples, cases and stories count even if they do not read the title. If they request a slide by number, name or subject ("go to slide 5", "the fourth mistake", "the context slide"), choose that slide. If they change subject halfway or correct themselves ("no, wait…"), use the last subject. A joke or funny aside is manter even if it recalls another slide; a case or example that EXPLAINS a slide topic counts as that slide. Choose manter for speech that does not fit any slide: casual chat, jokes, greetings, audience questions, hesitation ("let me see", "uh…"), comments about the presentation itself or a request with no subject ("next", "back one").',
      opcoes: opcoesSlide(DECKS['erros-ia']),
    },
    {
      id: 'pedido', tipo: 'choice', titulo: 'Request to change the presentation',
      pergunta: 'Did the person make a DIRECT REQUEST for the presentation to change slides NOW? Read "fala_recente" (the end is the newest). A request addressed to the presentation counts ("next", "move on", "back one", "go to the summary"). "Go back to the beginning" counts as a request to return to the start, even if the sentence continues. If they ask for a specific slide by number, name or subject ("go to slide 5", "the fourth mistake", "the context slide"), choose that slide. Mentioning a slide without asking to go there ("as I said at the beginning", "I will show that later") is no request. If they correct themselves ("next… no, wait"), use the last thing they said.',
      opcoes: opcoesPedido(DECKS['erros-ia']),
    },
    {
      id: 'topico', tipo: 'noul', titulo: 'Topic already covered', rotulo: 'already covered', limiar: 0.75,
      pergunta: 'Has the person ALREADY TALKED about the bullet below on this slide? Read "fala_no_slide" (everything said since the slide appeared). YES if the idea appeared in different words, as an example or as a case; they do not need to repeat the slide text. NO if the idea has not appeared, they discussed another similar bullet or only promised to cover it later ("I will talk about that in a moment").',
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
  // Natural, unstructured speech (NOT the slide text). atual = index of the slide on screen (0 = cover).
  // "keep" = stay on the current slide; bullets t0…t3 belong to the current slide.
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
