// An Editor That Cuts as You Speak: you record while talking and, on every sentence that closes, Jev decides whether it stays in the final
// cut or leaves (hesitation, off-camera talk, half sentence, repetition) and whether it redoes the previous one; when you stop, the edit is ready.
// Whatever is an explicit order the code decides by itself (emenda.mjs): "corta isso" removes what was said before, and when the same
// sentence is started again only the last attempt stays.
// To adapt (podcast, class, narration): replace the options of "tipo" and the rules of the questions; the cut timings live
// in emenda.mjs (PADRAO) and the screen in palco.js.

const corta = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; };

// how each previous sentence shows up to Jev (the page sends only the key; the text is this one)
const STATUS = {
  mantida: 'kept in the cut',
  pendente: 'no decision yet',
  suspensa: 'looks half finished (waiting for the next sentence)',
  cortada_metade: 'cut: was left half finished',
  cortada_refeita: 'cut: was redone afterwards',
  cortada_bastidor: 'cut: off-camera talk',
  cortada_hesitacao: 'cut: hesitation',
  cortada_repeticao: 'cut: repetition',
  cortada_apagada: 'cut: the person asked to cut it',
  cortada_comando: 'cut: it was an order to the edit',
  manual_mantida: 'the person asked to keep it',
  manual_cortada: 'the person asked to cut it',
};

// sentences of a sample recording, for the tests (the way the Chrome recognizer returns them: lowercase, no punctuation)
const P = {
  p1: 'hoje eu vou mostrar como',
  p2: 'não peraí',
  p3: 'hoje eu vou mostrar três jeitos de gravar um vídeo sem precisar editar depois',
  p4: 'é tipo assim',
  p5: 'o primeiro jeito é escrever o roteiro inteiro antes de ligar a câmera',
  p6: 'o segundo jeito é gravar em blocos curtos',
  p7: 'ops vou de novo',
  p8: 'o segundo jeito é gravar em blocos curtos de um minuto cada',
  p9: 'e o terceiro jeito é deixar o editor cortar os erros enquanto você fala',
};
const ant = (...xs) => xs.map(([texto, status]) => ({ texto, status }));

export default {
  id: 'editor-corta',
  titulo: 'An Editor That Cuts as You Speak',
  emoji: '✂️',
  categoria: 'ao-vivo',
  ordem: 0.6,
  resumo: 'Record while you speak. Made a mistake and started over, or said "cut that"? The mistake is already gone, and at the end you hear the edited take.',
  descricao: 'You press REC and talk. On every sentence that closes, Jev decides in ~0.3 s whether it stays or leaves (hesitation, off-camera talk, half sentence, repetition) and whether it is a new attempt at the previous one. What is an order from you the code obeys without asking: "corta isso", "apaga essa parte", "esquece o que eu falei", "vou de novo" remove what you just said, even said in the same breath; and when you restart the same sentence, only the last attempt stays. The timeline shows the cuts right away and, when you stop, the edited version is ready to listen to and download as .wav. To adapt, replace the cut rules with those of your format: podcast, class, narration.',
  marcas: ['imediato', 'lista fechada', 'limiar'],
  motor: 'palco',
  tema: { acento: '#14b8a6', acento2: '#f43f5e' },
  palco: {
    modulo: './palco.js', css: './palco.css', entrada: 'voz',
    comoTestar: 'press REC and record like in a real video: start a sentence and say "não, peraí", start over; restart the same sentence two or three times (only the last stays); say a sentence and add "corta isso"; drop an "é… tipo assim". When you stop, listen to the edited version and compare it with the original.',
  },
  contexto: {
    tarefa: 'editing a spoken recording (video for YouTube, podcast or class): deciding, sentence by sentence, what stays in the final cut',
  },
  decisoes: [
    {
      id: 'tipo', tipo: 'choice', titulo: 'What the sentence is',
      pergunta: 'Editing of a spoken recording (video, podcast or class). The current sentence has just been said and comes from automatic transcription, often without punctuation. Does it stay in the final cut? Classify the current sentence by what it is for the audience; the previous sentences (in the state) are only context. Rules: a sentence with a complete idea is content, even with an "é" or a "tipo" in the middle, even starting with "e", "então" or "aí", and even if it restarts a previous sentence (redoing a sentence to correct it is content). When in doubt between content and another option, choose content.',
      opcoes: [
        { id: 'conteudo', rotulo: 'Content', icone: '✅', tom: 'bom', desc: 'content: says something to the audience with the full meaning: an idea, explanation, example, step, opinion, greeting ("fala, pessoal") or call to action ("se inscreve no canal")' },
        { id: 'hesitacao', rotulo: 'Hesitation', icone: '😶', tom: 'ruim', desc: 'hesitation: the whole sentence is filler, with no idea at all: "é…", "hã", "hum", "tipo assim", "então…", "deixa eu ver", "como é que eu falo"' },
        { id: 'bastidor', rotulo: 'Off-camera', icone: '🎬', tom: 'ruim', desc: 'off-camera talk: recording talk, to yourself or to the crew, that is not for the audience: "ops", "errei", "vou de novo", "de novo", "corta essa", "peraí", "não, pera", "esqueci o que ia falar", "tá gravando?", "isso eu corto depois"' },
        { id: 'metade', rotulo: 'Half finished', icone: '✂️', tom: 'medio', desc: 'half finished: starts an idea and stops before completing the meaning (ends in "como", "que", "de", "é", "porque"…), or rambles and gives up in the middle' },
        { id: 'repeticao', rotulo: 'Repetition', icone: '🔁', tom: 'ruim', desc: 'repetition: only repeats an idea that ALREADY STAYED in the cut in a previous sentence, adding nothing ("como eu falei…", "ou seja, é isso", "é isso, é isso aí")' },
      ],
    },
    {
      id: 'refaz_anterior', tipo: 'noul', titulo: 'Redid the previous one?', rotulo: 'new attempt at the previous sentence', icone: '↻', limiar: 0.5,
      pergunta: 'Editing of a recording: did the person make a mistake and restart the sentence? Compare the current sentence with the previous one (both are below). YES when the current sentence is a new attempt at the previous one: it says the same idea again, almost always restarting with the same words, to correct a mistake, swap a word, complete what was left half finished or say it better (then the previous one leaves the cut). NO when the current sentence continues the subject, adds new information, moves to the next item (e.g. "o primeiro…" and then "o segundo…"), deliberately returns to something already said ("como eu falei", "ou seja", "resumindo"), is an off-camera remark or a hesitation, or talks about something else, even using similar words.',
    },
    {
      id: 'continua_anterior', tipo: 'noul', titulo: 'Completes the previous one?', rotulo: 'continuation of the half sentence', icone: '↪', limiar: 0.5,
      pergunta: 'Editing of a recording: the previous sentence was left half finished. Is the current sentence the CONTINUATION of it, said after a pause (both together form one sentence)? YES when the current sentence starts where the previous one stopped, without repeating the beginning, and completes the meaning (e.g. «o primeiro jeito é» + «gravar tudo de uma vez»). NO when the current sentence restarts the sentence from the beginning (new attempt), is an off-camera remark or a hesitation, or talks about something else.',
    },
    {
      id: 'manda_apagar', tipo: 'noul', titulo: 'Asked to cut?', rotulo: 'order to cut what was said', icone: '🗣️', limiar: 0.6,
      pergunta: 'Editing of a recording: in the current sentence, is the person talking to the EDIT and asking to remove what they just said? YES when the sentence is an order or a warning that the previous passage does not work: cut, delete, remove, forget, disregard, redo or record again ("corta isso", "apaga essa parte", "esquece o que eu falei", "isso não ficou bom, de novo", "não gostei, vou refazer", "errei, deixa eu falar de novo"). NO when the sentence is content for the audience, even using those words to talk about something else ("o editor corta os erros sozinho", "não esquece de se inscrever", "corta a cebola em cubos"), when it is only a hesitation, or an off-camera remark that asks to remove nothing ("tá gravando?", "deixa eu ver aqui", "peraí").',
    },
    {
      id: 'gancho', tipo: 'score', titulo: 'Opening hook',
      pergunta: 'Opening of a video: does this sentence hold whoever just hit play? Judge only the sentence below, as it is.',
      niveis: [
        { rotulo: 'weak', desc: 'not a content opening (off-camera talk, hesitation, half sentence) or generic ("oi, tudo bem", "bom dia, pessoal")' },
        { rotulo: 'lukewarm', desc: 'only announces the theme, with no promise ("hoje eu vou falar de edição")' },
        { rotulo: 'good', desc: 'promises a clear result or brings a number ("três dicas para gravar melhor")' },
        { rotulo: 'strong', desc: 'concrete, specific promise + curiosity or a pain of the audience ("o erro que faz você perder metade da audiência", "como dobrar as visualizações sem gastar nada")' },
      ],
    },
  ],
  jogadas: {
    // on every sentence the recognizer closes: the sentence, the 3 previous ones with what was already decided, and who to compare with
    frase: {
      estado: (d) => {
        const ants = Array.isArray(d.anteriores) ? d.anteriores.slice(-3) : [];
        return {
          frase_atual: corta(d.frase, 320),
          frases_anteriores: ants.length
            ? ants.map((a) => ({ frase: corta(a && a.texto, 200), decisao: STATUS[a && a.status] || STATUS.pendente }))
            : 'none: this is the first sentence of the recording',
        };
      },
      perguntas: (d) => {
        const f = corta(d.frase, 320);
        const q = [{ chave: 'tipo', decisao: 'tipo', alvo: `Frase atual: «${f}»` }];
        if (d.comparar) q.push({ chave: 'refaz', decisao: 'refaz_anterior', alvo: `Frase anterior: «${corta(d.comparar, 300)}»\nFrase atual: «${f}»` });
        if (d.metade) q.push({ chave: 'continua', decisao: 'continua_anterior', alvo: `Frase que ficou pela metade: «${corta(d.metade, 300)}»\nFrase atual: «${f}»` });
        if (d.abertura) q.push({ chave: 'gancho', decisao: 'gancho', alvo: `Frase: «${f}»` });
        if (d.curta) q.push({ chave: 'apagar', decisao: 'manda_apagar', alvo: `Frase atual: «${f}»` });
        return q;
      },
    },
  },
  testes: [
    // the sample recording, sentence by sentence, with what the screen really sends
    { titulo: 'abandoned start', jogada: 'frase', dados: { frase: P.p1, abertura: true }, esperado: { tipo: 'metade', gancho: 0 } },
    { titulo: 'não, peraí', jogada: 'frase', dados: { frase: P.p2, anteriores: ant([P.p1, 'suspensa']), comparar: P.p1, metade: P.p1, abertura: true }, esperado: { tipo: 'bastidor', refaz: false, continua: false, gancho: 0 } },
    { titulo: 'restarts the opening', jogada: 'frase', dados: { frase: P.p3, anteriores: ant([P.p1, 'cortada_metade'], [P.p2, 'cortada_bastidor']), comparar: P.p1, abertura: true }, esperado: { tipo: 'conteudo', refaz: true, gancho: [2, 3] } },
    { titulo: 'é… tipo assim', jogada: 'frase', dados: { frase: P.p4, anteriores: ant([P.p2, 'cortada_bastidor'], [P.p3, 'mantida']), comparar: P.p3, abertura: true }, esperado: { tipo: 'hesitacao', refaz: false } },
    { titulo: 'primeiro item', jogada: 'frase', dados: { frase: P.p5, anteriores: ant([P.p3, 'mantida'], [P.p4, 'cortada_hesitacao']), comparar: P.p3, abertura: true }, esperado: { tipo: 'conteudo', refaz: false } },
    { titulo: 'segundo item', jogada: 'frase', dados: { frase: P.p6, anteriores: ant([P.p3, 'mantida'], [P.p4, 'cortada_hesitacao'], [P.p5, 'mantida']), comparar: P.p5 }, esperado: { tipo: 'conteudo', refaz: false } },
    { titulo: 'ops, vou de novo', jogada: 'frase', dados: { frase: P.p7, anteriores: ant([P.p4, 'cortada_hesitacao'], [P.p5, 'mantida'], [P.p6, 'mantida']), comparar: P.p6 }, esperado: { tipo: 'bastidor', refaz: false } },
    { titulo: 'refaz o segundo item', jogada: 'frase', dados: { frase: P.p8, anteriores: ant([P.p5, 'mantida'], [P.p6, 'mantida'], [P.p7, 'cortada_bastidor']), comparar: P.p6 }, esperado: { tipo: 'conteudo', refaz: true } },
    { titulo: 'terceiro item', jogada: 'frase', dados: { frase: P.p9, anteriores: ant([P.p6, 'cortada_refeita'], [P.p7, 'cortada_bastidor'], [P.p8, 'mantida']), comparar: P.p8 }, esperado: { tipo: 'conteudo', refaz: false } },
    { titulo: 'repeats what was already said', jogada: 'frase', dados: { frase: 'como eu falei o editor corta os erros sozinho', anteriores: ant([P.p7, 'cortada_bastidor'], [P.p8, 'mantida'], [P.p9, 'mantida']), comparar: P.p9 }, esperado: { tipo: 'repeticao', refaz: false } },
    // outros jeitos de errar numa gravação
    { titulo: 'greeting', jogada: 'frase', dados: { frase: 'fala pessoal tudo bem', abertura: true }, esperado: { tipo: 'conteudo', gancho: 0 } },
    { titulo: 'deixa eu ver', jogada: 'frase', dados: { frase: 'deixa eu ver', anteriores: ant(['o primeiro passo é abrir o editor', 'mantida']), comparar: 'o primeiro passo é abrir o editor' }, esperado: { tipo: 'hesitacao', refaz: false } },
    { titulo: 'cut that', jogada: 'frase', dados: { frase: 'corta essa parte', anteriores: ant(['o preço é trezentos reais', 'mantida']) }, esperado: { tipo: 'bastidor' } },
    { titulo: 'is it recording', jogada: 'frase', dados: { frase: 'tá gravando', abertura: true }, esperado: { tipo: 'bastidor', gancho: 0 } },
    { titulo: 'and the secret is', jogada: 'frase', dados: { frase: 'e o segredo é', anteriores: ant(['hoje eu vou falar de iluminação', 'mantida']) }, esperado: { tipo: 'metade' } },
    { titulo: 'continues after the pause', jogada: 'frase', dados: { frase: 'gravar tudo de uma vez sem parar', anteriores: ant(['o primeiro jeito é', 'suspensa']), comparar: 'o primeiro jeito é', metade: 'o primeiro jeito é' }, esperado: { continua: true, refaz: false, tipo: ['conteudo', 'metade'] } },
    { titulo: 'restarting is not continuing', jogada: 'frase', dados: { frase: 'hoje eu vou mostrar três jeitos de editar', anteriores: ant([P.p1, 'suspensa']), comparar: P.p1, metade: P.p1 }, esperado: { continua: false, refaz: true, tipo: 'conteudo' } },
    { titulo: 'hum', jogada: 'frase', dados: { frase: 'hum', anteriores: ant(['vamos falar de microfone', 'mantida']) }, esperado: { tipo: 'hesitacao' } },
    { titulo: 'I forgot', jogada: 'frase', dados: { frase: 'esqueci o que eu ia falar', anteriores: ant(['o terceiro motivo é', 'suspensa']), metade: 'o terceiro motivo é' }, esperado: { tipo: 'bastidor', continua: false } },
    { titulo: 'então…', jogada: 'frase', dados: { frase: 'então', anteriores: ant(['o primeiro passo é abrir o editor', 'mantida']), comparar: 'o primeiro passo é abrir o editor' }, esperado: { tipo: 'hesitacao', refaz: false } },
    { titulo: 'abertura de podcast', jogada: 'frase', dados: { frase: 'hoje a gente conversa com a Marina que saiu do zero e chegou a mil alunos em seis meses', abertura: true }, esperado: { tipo: 'conteudo', gancho: [2, 3] } },
    { titulo: 'call to action', jogada: 'frase', dados: { frase: 'se esse vídeo te ajudou se inscreve no canal', anteriores: ant(['e o terceiro é pedir ajuda', 'mantida']), comparar: 'e o terceiro é pedir ajuda' }, esperado: { tipo: 'conteudo', refaz: false } },
    { titulo: 'troca uma palavra', jogada: 'frase', dados: { frase: 'o curso custa duzentos e noventa e sete reais', anteriores: ant(['o curso custa trezentos reais', 'mantida']), comparar: 'o curso custa trezentos reais' }, esperado: { tipo: 'conteudo', refaz: true } },
    { titulo: 'next step', jogada: 'frase', dados: { frase: 'depois você arrasta o vídeo para a linha do tempo', anteriores: ant(['o primeiro passo é abrir o editor', 'mantida']), comparar: 'o primeiro passo é abrir o editor' }, esperado: { tipo: 'conteudo', refaz: false } },
    { titulo: 'no wait, again', jogada: 'frase', dados: { frase: 'não pera vou começar de novo', anteriores: ant(['a primeira coisa que eu faço de manhã é', 'suspensa']), metade: 'a primeira coisa que eu faço de manhã é' }, esperado: { tipo: 'bastidor', continua: false } },
    { titulo: 'because when you', jogada: 'frase', dados: { frase: 'isso acontece porque quando você', anteriores: ant(['o vídeo trava no meio', 'mantida']) }, esperado: { tipo: 'metade' } },
    { titulo: 'with punctuation', jogada: 'frase', dados: { frase: 'Ops, deixa eu repetir essa.', anteriores: ant(['O microfone de lapela custa cem reais.', 'mantida']), comparar: 'O microfone de lapela custa cem reais.' }, esperado: { tipo: 'bastidor', refaz: false } },
    { titulo: 'I will cut it later', jogada: 'frase', dados: { frase: 'isso aqui eu corto depois', anteriores: ant(['então vamos para a segunda parte', 'mantida']) }, esperado: { tipo: 'bastidor' } },
    { titulo: 'off-camera talk stuck to the restart', jogada: 'frase', dados: { frase: 'não peraí hoje eu vou mostrar três jeitos de gravar melhor', anteriores: ant([P.p1, 'suspensa']), comparar: P.p1, metade: P.p1 }, esperado: { tipo: 'conteudo', refaz: true } },
    { titulo: 'lesson', jogada: 'frase', dados: { frase: 'a fotossíntese acontece nas folhas onde a luz vira energia para a planta', anteriores: ant(['hoje a aula é de biologia', 'mantida']), comparar: 'hoje a aula é de biologia' }, esperado: { tipo: 'conteudo', refaz: false } },
    // orders to the edit that the code does not know (the known ones, "corta isso", the code cuts without asking)
    { titulo: 'it did not come out well', jogada: 'frase', dados: { frase: 'isso não ficou bom', curta: true, anteriores: ant(['o curso custa trezentos reais', 'mantida']), comparar: 'o curso custa trezentos reais' }, esperado: { tipo: 'bastidor', apagar: true, refaz: false } },
    { titulo: 'I did not like it, again', jogada: 'frase', dados: { frase: 'não gostei vou refazer', curta: true, anteriores: ant(['o primeiro passo é abrir o editor', 'mantida']), comparar: 'o primeiro passo é abrir o editor' }, esperado: { tipo: 'bastidor', apagar: true } },
    { titulo: 'disregard it', jogada: 'frase', dados: { frase: 'desconsidera essa última frase', curta: true, anteriores: ant(['o frete é grátis para todo o Brasil', 'mantida']) }, esperado: { tipo: 'bastidor', apagar: true } },
    { titulo: 'cuts, talking about editing', jogada: 'frase', dados: { frase: 'o editor corta os erros sozinho', curta: true, anteriores: ant([P.p9, 'mantida']), comparar: P.p9 }, esperado: { tipo: ['conteudo', 'repeticao'], apagar: false } },
    { titulo: 'do not forget to subscribe', jogada: 'frase', dados: { frase: 'não esquece de se inscrever no canal', curta: true, anteriores: ant(['e o terceiro é pedir ajuda', 'mantida']) }, esperado: { tipo: 'conteudo', apagar: false } },
    { titulo: 'is it recording does not cut', jogada: 'frase', dados: { frase: 'tá gravando', curta: true, abertura: true }, esperado: { tipo: 'bastidor', apagar: false } },
    { titulo: 'deixa eu ver does not cut', jogada: 'frase', dados: { frase: 'deixa eu ver aqui', curta: true, anteriores: ant(['o primeiro passo é abrir o editor', 'mantida']) }, esperado: { tipo: 'hesitacao', apagar: false } },
    { titulo: 'é isso, é isso aí', jogada: 'frase', dados: { frase: 'é isso é isso aí', anteriores: ant([P.p8, 'mantida'], [P.p9, 'mantida']), comparar: P.p9 }, esperado: { tipo: ['repeticao', 'hesitacao'], refaz: false } },
  ],
};
