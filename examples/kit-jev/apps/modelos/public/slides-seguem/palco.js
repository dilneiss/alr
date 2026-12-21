// Screen for "Slides That Follow Your Speech": a Keynote that listens. On every pause, ONE call (play "ouvir")
// decides which slide you are talking about, whether you asked for "next" / "back one" / "slide 5", and which topics you covered.
// Change rule (measured with Jev): specific request (start, summary, "slide 5") > another slide's subject with
// confidence ≥ limiar.slide > "next" / "back one". Loose chat falls into "manter" and the slide stays.

const LARG = 1600;               // the slide is drawn at 1600×900 and scaled whole, like in Keynote
const JANELA = 24;               // words of "recent speech" (since the last change): decides the slide and the request
const NO_SLIDE = 110;            // words that count for the current slide's topics
const SALTO = 30;                // when jumping by subject, the last words already count for the new slide
const INTERVALO = 600;           // at least 600 ms between calls (one at a time)
const CHAVE_DECK = 'slides-seguem:deck', CHAVE_MD = 'slides-seguem:meu-deck';
const ICONES = ['🎯', '💡', '🚀', '🧭', '📈', '🧩', '🔑', '✨', '📌', '🛠️', '🌱'];

const EXEMPLO_MD = `# 🚀 My product in 3 minutes
- The problem we solve
- Who it is for
- What changes in practice

# ⚙️ How it works
- You sign up in 1 minute
- Connect your spreadsheet
- Get the report every Monday

# 💰 How much it costs
- Free plan to try
- Full plan per month
- Cancel anytime

# ✅ Summary
- Problem, solution and price
- Next step: try it free`;

// example lines (go through the same microphone path), by deck
const EXEMPLOS = {
  'erros-ia': [
    { rotulo: '🔒 jump to the data', texto: 'Oh, and some people paste the whole client contract into the chat, with their national ID and everything!' },
    { rotulo: '😄 joke (stays)', texto: 'Honestly, I swear I did not make this slide with AI, okay? Haha.' },
    { rotulo: '⏭️ next', texto: 'Alright, next.' },
    { rotulo: '⏪ back to the start', texto: 'Going back to the start: almost everyone has tried it, right?' },
    { rotulo: '⏩ go to the summary', texto: 'Okay, to wrap up, let us go to the summary.' },
  ],
  'whatsapp-ia': [
    { rotulo: '🪃 the customer who vanished', texto: 'And that customer who asked for the price and vanished? You can follow up after a couple of days.' },
    { rotulo: '😄 joke (stays)', texto: 'I rehearsed this talk for my cat yesterday and he fell asleep on the second slide, really.' },
    { rotulo: '⏭️ skip ahead', texto: 'Move on.' },
    { rotulo: '⏮️ back one', texto: 'Go back one.' },
    { rotulo: '⏩ go to the summary', texto: 'Let us go to the summary.' },
  ],
  proprio: [
    { rotulo: '⏭️ next', texto: 'Alright, next.' },
    { rotulo: '⏮️ back one', texto: 'Go back one.' },
    { rotulo: '⏪ back to the start', texto: 'Going back to the start.' },
    { rotulo: '⏩ go to the summary', texto: 'Okay, to wrap up, let us go to the summary.' },
  ],
};

// the ▶ demo (measured with Jev: the joke and "let me see" stay; the contract jumps to slide 5)
const DEMO = [
  'Good morning, everyone! Today I am going to talk about AI at work.',
  'Who here has already tried it? Right, almost everyone, huh?',
  'But using it for real, every day, few people do.',
  'Okay, next.',
  'The first mistake is asking without context: the person only writes "write an email to the client" and that is it.',
  'But the AI does not know who your client is, or the tone you want.',
  'Honestly, I swear I did not make this slide with AI, okay? Haha.',
  'Let me see… where was I?',
  'Oh, and one thing that gives me chills: some people paste the whole client contract into the chat, with their national ID and everything!',
  'That is not okay, you know? Replace the client name with a nickname.',
  'Going back to the start: I said almost everyone has already tried it, right?',
  'So, to wrap up, let us go to the summary.',
  'To summarize: context and examples always, review before sending, no confidential data, and take it slow, one thing at a time.',
];

const PEDIDO_TXT = {
  avancar: ['⏭️', 'You asked: next slide'], voltar: ['⏮️', 'You asked: back one'],
  inicio: ['⏪', 'You asked: the start'], resumo: ['⏩', 'You asked: the summary'], nenhum: ['🗣️', 'No request'],
};
const PEDIDO_CURTO = { avancar: 'next', voltar: 'back one', inicio: 'start', resumo: 'summary', nenhum: 'none' };
const PEDIU = { avancar: 'Asked for next', voltar: 'Asked to go back one', inicio: 'Asked for the start', resumo: 'Asked for the summary' };

const palavras = (t) => String(t || '').split(/\s+/).filter(Boolean);
const ler = (k) => { try { return localStorage.getItem(k); } catch { return null; } };
const guardar = (k, v) => { try { localStorage.setItem(k, v); } catch { /* no storage: just does not remember */ } };

// "# title" opens a slide, "- topic" (or *, •, 1.) is a topic; an emoji at the start of the title becomes the slide picture
export function lerMarkdown(md) {
  const slides = [];
  let s = null;
  for (const bruta of String(md || '').split(/\r?\n/)) {
    const linha = bruta.trim();
    if (!linha) continue;
    let m = linha.match(/^#{1,6}\s*(.*)$/);
    if (m) { s = { titulo: m[1].trim(), topicos: [] }; slides.push(s); continue; }
    m = linha.match(/^(?:[-*•+]|\d+[.)])\s+(.*)$/);
    const texto = (m ? m[1] : linha).trim();
    if (!texto) continue;
    if (!s) { s = { titulo: texto, topicos: [] }; slides.push(s); continue; }
    s.topicos.push(texto);
  }
  const corta = (t, n) => (t.length > n ? t.slice(0, n - 1).trimEnd() + '…' : t);
  return slides.filter((x) => x.titulo).slice(0, 12).map((x) => {
    const em = x.titulo.match(/^(\p{Extended_Pictographic}(?:\uFE0F|\u200D\p{Extended_Pictographic}|\p{Emoji_Modifier})*)\s*/u);
    return { titulo: corta(em ? x.titulo.slice(em[0].length) : x.titulo, 90) || 'Slide', emoji: em ? em[1] : null, topicos: x.topicos.slice(0, 5).map((t) => corta(t, 100)) };
  });
}

export async function montar(api) {
  const { area, spec, ui, som } = api;
  const { el, fmt, sleep, toast, modal } = ui;
  const L = spec.limiar;
  const DECKS = spec.decks;

  // ---------- state ----------
  let deck = null;              // { id, titulo, curto, emoji, slides: [{ titulo, kicker, emoji, topicos }] }
  let atual = 0;                // slide on screen
  let acesos = [];              // per slide: Set of topics already spoken (stay lit)
  let visitas = [];             // per slide: how many words were said on it
  let corte = 0;                // word where "recent speech" starts (advanced on each slide change)
  let inicioSlide = 0;          // word where the current slide's speech starts
  let versao = 0;               // changes on each switch: a late response is discarded
  let voando = false, querDeNovo = false, ultimoEnvio = 0, timerEnvio = null, ultimaAssinatura = '';
  let tSelo = null, tFaltou = null;

  // ---------- screen ----------
  const raiz = el('div', { class: 'ss' });
  const cena = el('div', { class: 'ss-cena' });
  const selo = el('div', { class: 'ss-selo', role: 'status' });
  const faltouEl = el('div', { class: 'ss-faltou', role: 'status' });
  const anuncio = el('p', { class: 'ss-anuncio', 'aria-live': 'polite' });
  const btCheia = el('button', { class: 'ss-bt ss-bt-cheia', type: 'button', title: 'Fullscreen (F)', onclick: () => alternarCheia() }, [el('span', { class: 'ic', text: '⛶' }), el('span', { class: 'tx', text: 'Fullscreen' })]);
  const btSair = el('button', { class: 'ss-sair', type: 'button', 'aria-label': 'Exit full screen', title: 'Exit full screen (Esc)', onclick: () => alternarCheia() }, ['✕']);
  const vagaFitaCheia = el('div', { class: 'ss-fita-cheia' });
  const moldura = el('div', { class: 'ss-moldura' }, [cena, selo, faltouEl, vagaFitaCheia, btSair]);
  const caixaSlide = el('div', { class: 'ss-caixa' }, [moldura]);
  const filme = el('div', { class: 'ss-filme', role: 'list', 'aria-label': 'Os slides do deck' });
  const btDecks = el('button', { class: 'ss-bt', type: 'button', title: 'Switch deck or paste your own', onclick: () => abrirDecks() }, [el('span', { class: 'ic', text: '📚' }), el('span', { class: 'tx', text: 'Decks' })]);
  const btRecomecar = el('button', { class: 'ss-bt', type: 'button', title: 'Restart: back to the cover and clear the topics', 'aria-label': 'Restart', onclick: () => recomecar(true) }, [el('span', { class: 'ic', text: '↺' }), el('span', { class: 'tx', text: 'Restart' })]);
  const rolo = el('div', { class: 'ss-rolo' }, [filme]);
  const esq = el('section', { class: 'ss-esq', 'aria-label': 'Presentation' }, [caixaSlide, rolo]);

  // panel: what Jev is thinking
  const ponto = el('i', { class: 'ss-ponto', 'aria-hidden': 'true' });
  const estadoOuvido = el('span', { class: 'ss-ouve', text: 'Ready to listen' });
  const vagaFita = el('div', { class: 'ss-fita' });
  const probs = el('ol', { class: 'ss-probs', 'aria-label': 'Chance of each slide being the subject of your talk' });
  const decisao = el('div', { class: 'ss-decisao', role: 'status' }, [el('span', { class: 'ic', text: '🎙️' }), el('div', {}, [el('b', { text: 'Speak and the slide follows you' }), el('span', { text: 'Change subject, tell a joke, say "next".' })])]);
  const faltas = el('div', { class: 'ss-faltas', hidden: true });
  const painel = el('aside', { class: 'ss-painel', 'aria-label': 'What Jev decided' }, [
    el('header', {}, [el('h3', {}, [ponto, estadoOuvido]), api.som.botao(el)]),
    vagaFita,
    el('div', { class: 'ss-sec-t' }, [el('span', { text: 'Which slide are you talking about?' }), el('span', { class: 'ss-leg', text: `┆ switches above ${fmt.pct(L.slide)}` })]),
    el('div', { class: 'ss-probs-caixa' }, [probs, el('i', { class: 'ss-linha-limiar', 'aria-hidden': 'true' })]),
    decisao,
    faltas,
    el('div', { class: 'ss-ferr' }, [btDecks, btCheia, btRecomecar]),
  ]);
  painel.style.setProperty('--limiar', String(L.slide));

  const barra = api.voz.barraVoz({
    exemplos: EXEMPLOS['erros-ia'],
    dica: 'Press the microphone and present: the slide follows you',
    placeholder: 'Or type what you would say and press Enter',
    onTexto: () => { if (linhaVoz) linhaVoz.scrollTop = linhaVoz.scrollHeight; },   // always shows the newest words
    onPausa: () => pedir(),
  });
  const vagaVoz = el('div', { class: 'ss-voz' }, [barra.no]);
  const linhaVoz = barra.no.querySelector('.mj-voz-linha');

  raiz.append(esq, painel, vagaVoz, anuncio);
  area.append(raiz);
  vagaFita.append(api.fita.no);
  new MutationObserver(() => {
    const ouvindo = barra.no.classList.contains('ouvindo'), simulando = barra.no.classList.contains('simulando');
    raiz.classList.toggle('ouvindo', ouvindo || simulando);
    estadoOuvido.textContent = ouvindo || simulando ? 'Jev is listening' : 'Ready to listen';
  }).observe(barra.no, { attributes: true, attributeFilter: ['class'] });

  // the slide (1600×900) follows the frame size
  const escala = new ResizeObserver((ents) => { for (const e of ents) e.target.style.setProperty('--k', (e.contentRect.width / LARG).toFixed(5)); });
  escala.observe(moldura);

  // ---------- draw a slide ----------
  function desenhoDe(s, i) { return s.emoji || (i === 0 && deck.emoji) || (layoutDe(i) === 'resumo' ? '🏁' : ICONES[i % ICONES.length]); }
  function layoutDe(i) { return i === 0 ? 'capa' : i === deck.slides.length - 1 && deck.slides.length > 2 ? 'resumo' : 'topicos'; }

  function montarSlide(i) {
    const s = deck.slides[i], n = deck.slides.length, lay = layoutDe(i);
    const tops = el('ul', { class: 'ss-s-tops' }, s.topicos.map((t, j) => el('li', { class: 'ss-top', 'data-j': String(j) }, [
      el('span', { class: 'ss-top-bola', 'aria-hidden': 'true', html: '<svg viewBox="0 0 24 24"><path d="M5 12.5l4.2 4.2L19 7"/></svg>' }),
      el('span', { class: 'ss-top-txt' }, [el('span', { class: 'ss-tinta', text: t })]),
    ])));
    const kicker = s.kicker || (i === 0 ? 'Presentation' : lay === 'resumo' ? 'Summary' : `Slide ${i + 1}`);
    const lenT = s.titulo.length;
    const sl = el('div', { class: `ss-slide lay-${lay} t-${lenT > 52 ? 'xl' : lenT > 36 ? 'l' : lenT > 22 ? 'm' : 's'}`, 'data-i': String(i), style: { '--gx': `${78 - (i % 4) * 9}%`, '--gy': `${14 + (i % 3) * 8}%`, '--prog': ((i + 1) / n).toFixed(3) } }, [
      el('div', { class: 'ss-s-corpo' }, [
        el('p', { class: 'ss-s-kicker', text: kicker }),
        el('h2', { class: 'ss-s-titulo', text: s.titulo }),
        tops,
      ]),
      el('div', { class: 'ss-s-emoji', 'aria-hidden': 'true' }, [el('span', { text: desenhoDe(s, i) })]),
      el('div', { class: 'ss-s-rodape' }, [el('span', { text: i === 0 ? '🎙️ Speak and the slide follows you' : deck.titulo }), el('b', { text: `${i + 1} / ${n}` })]),
      el('i', { class: 'ss-s-prog', 'aria-hidden': 'true' }),
    ]);
    pintarTopicos(i, sl);
    return sl;
  }

  // pasted deck with long text: shrinks the font until it fits (the slide has a fixed size, so measure once)
  const medidor = el('div', { class: 'ss-medidor', 'aria-hidden': 'true' });
  raiz.append(medidor);
  const ajuste = new Map();
  function caber(i, sl) {
    if (ajuste.has(i)) { if (ajuste.get(i)) sl.classList.add('fit-' + ajuste.get(i)); return; }
    const teste = montarSlideCru(i);
    medidor.append(teste);
    let nivel = 0;
    const corpo = teste.querySelector('.ss-s-corpo');
    while (nivel < 5 && corpo.scrollHeight > corpo.clientHeight + 2) { teste.classList.remove('fit-' + nivel); nivel++; teste.classList.add('fit-' + nivel); }
    teste.remove();
    ajuste.set(i, nivel);
    if (nivel) sl.classList.add('fit-' + nivel);
  }
  function montarSlideCru(i) { const sl = montarSlide(i); sl.style.transform = 'none'; return sl; }
  function slideCompleto(i) { const sl = montarSlide(i); caber(i, sl); return sl; }

  function pintarTopicos(i, raizSlide) {
    const alvo = raizSlide ? [raizSlide] : raiz.querySelectorAll(`.ss-slide[data-i="${i}"]`);
    const ac = acesos[i] || new Set();
    for (const sl of alvo) sl.querySelectorAll('.ss-top').forEach((li) => li.classList.toggle('aceso', ac.has(+li.dataset.j)));
  }

  // ---------- filmstrip ----------
  let minis = [];
  function montarFilme() {
    filme.innerHTML = ''; minis = [];
    deck.slides.forEach((s, i) => {
      const tela = el('div', { class: 'ss-mini-tela' }, [slideCompleto(i)]);
      const b = el('button', { class: 'ss-mini', type: 'button', role: 'listitem', 'aria-label': `Go to slide ${i + 1}: ${s.titulo}`, title: `${i + 1}. ${s.titulo}`, onclick: () => irPara(i, { motivo: 'mao' }) }, [
        tela, el('span', { class: 'ss-mini-n', text: String(i + 1) }), el('span', { class: 'ss-mini-selo', 'aria-hidden': 'true' }),
      ]);
      escala.observe(tela);
      filme.append(b); minis.push(b);
    });
    marcarFilme();
  }
  function marcarFilme() {
    minis.forEach((b, i) => {
      b.classList.toggle('atual', i === atual);
      b.setAttribute('aria-current', i === atual ? 'true' : 'false');
      const tot = deck.slides[i].topicos.length, ac = (acesos[i] || new Set()).size;
      const selo = b.querySelector('.ss-mini-selo');
      const completo = tot > 0 && ac === tot, falta = visitas[i] > 0 && i !== atual && ac < tot;
      b.classList.toggle('completo', completo);
      b.classList.toggle('falta', !completo && falta);
      selo.textContent = completo ? '✓' : falta ? String(tot - ac) : '';
      selo.title = falta ? `still need to cover ${tot - ac} topic(s)` : '';
    });
    desenharFaltas();
    const b = minis[atual];
    if (b && filme.scrollWidth > filme.clientWidth) b.scrollIntoView({ block: 'nearest', inline: 'center', behavior: ui.reduzMovimento ? 'auto' : 'smooth' });
  }

  // the "Still to cover" list (slides you already passed): clicking goes back to the slide
  function desenharFaltas() {
    const itens = [];
    deck.slides.forEach((s, i) => {
      if (i === atual || !(visitas[i] > 0)) return;
      s.topicos.forEach((t, j) => { if (!acesos[i].has(j)) itens.push({ i, t }); });
    });
    faltas.innerHTML = '';
    if (itens.length) {
      const { i, t } = itens[0];
      faltas.append(
        el('span', { class: 'ss-faltas-t', text: 'Still missing:' }),
        el('button', { type: 'button', title: `Still to cover: ${itens.map((x) => `${x.t} (slide ${x.i + 1})`).join('; ')}. Click to go back to slide ${i + 1}.`, onclick: () => irPara(i, { motivo: 'mao' }) }, [el('b', { text: String(i + 1) }), el('span', { text: t })]),
        itens.length > 1 ? el('span', { class: 'mais', text: `+${itens.length - 1}` }) : null,
      );
    }
    faltas.hidden = !itens.length;
  }

  // ---------- odds panel ----------
  let linhas = [];
  function montarProbs() {
    probs.innerHTML = ''; linhas = [];
    const itens = deck.slides.map((s, i) => ({ id: 's' + (i + 1), n: String(i + 1), nome: s.titulo }));
    itens.push({ id: 'manter', n: '💬', nome: 'Loose chat: stays' });
    for (const it of itens) {
      const li = el('li', { class: 'ss-prob' + (it.id === 'manter' ? ' manter' : ''), 'data-id': it.id }, [
        el('i', { class: 'br', 'aria-hidden': 'true' }), el('span', { class: 'n', text: it.n }), el('span', { class: 'nm', text: it.nome }), el('span', { class: 'pc mj-num', text: '—' }),
      ]);
      probs.append(li); linhas.push(li);
    }
    probs.classList.toggle('muitos', itens.length > 9);
    if (itens.length > 9) linhas.forEach((li, k) => { li.hidden = li.dataset.id !== 'manter' && k >= 7; });   // large deck: 7 rows + loose chat
    marcarProbs();
  }
  function marcarProbs() { linhas.forEach((li) => li.classList.toggle('atual', li.dataset.id === 's' + (atual + 1))); }
  function desenharProbs(p) {
    const lista = linhas.map((li) => ({ li, v: p ? p[li.dataset.id] : null }));
    for (const { li, v } of lista) {
      li.style.setProperty('--p', v == null ? '0' : Math.max(0.004, v).toFixed(3));
      li.querySelector('.pc').textContent = v == null ? '—' : v >= 0.995 ? '99%' : v < 0.01 ? '0%' : fmt.pct(v);
      li.title = v == null && p ? 'the cover only returns when you ask ("back to the beginning")' : '';
      li.classList.toggle('fora', v == null && !!p);
      li.classList.toggle('topo', v != null && v >= L.slide);
    }
    // many slides (pasted deck): show only the most likely
    if (probs.classList.contains('muitos') && p) {
      const ordem = lista.filter((x) => x.li.dataset.id !== 'manter').sort((a, b) => (b.v || 0) - (a.v || 0)).slice(0, 7).map((x) => x.li);
      linhas.forEach((li) => { li.hidden = li.dataset.id !== 'manter' && !ordem.includes(li); });
    }
  }
  function mostrarDecisao(ic, titulo, detalhe, tom = '') {
    decisao.className = 'ss-decisao ' + tom;
    decisao.innerHTML = '';
    decisao.append(el('span', { class: 'ic', text: ic }), el('div', {}, [el('b', { text: titulo }), detalhe ? el('span', { text: detalhe }) : null]));
    if (!ui.reduzMovimento) decisao.animate([{ transform: 'translateY(4px)', opacity: 0.4 }, { transform: 'none', opacity: 1 }], { duration: 320, easing: 'cubic-bezier(.2,.8,.2,1)' });
  }

  // ---------- change slide (with transition) ----------
  function mostrarSlide(i, de) {
    const novo = el('div', { class: 'ss-folha' }, [slideCompleto(i)]);
    const velhas = [...cena.children];
    cena.append(novo);
    if (ui.reduzMovimento || de == null) { velhas.forEach((v) => v.remove()); return; }
    const longe = Math.abs(i - de) > 1, frente = i > de;
    const ease = 'cubic-bezier(.2,.8,.2,1)';
    const entra = longe
      ? [{ opacity: 0, transform: 'scale(1.08)', filter: 'blur(6px)' }, { opacity: 1, transform: 'none', filter: 'blur(0)' }]
      : [{ opacity: 0, transform: `translateX(${frente ? 7 : -7}%) scale(.97)` }, { opacity: 1, transform: 'none' }];
    const sai = longe
      ? [{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'scale(.9)' }]
      : [{ opacity: 1, transform: 'none' }, { opacity: 0, transform: `translateX(${frente ? -7 : 7}%) scale(.97)` }];
    novo.animate(entra, { duration: longe ? 520 : 440, easing: ease });
    velhas.forEach((v) => { v.classList.add('saindo'); const a = v.animate(sai, { duration: 380, easing: ease, fill: 'forwards' }); a.onfinish = () => v.remove(); setTimeout(() => v.remove(), 700); });
  }

  function irPara(i, { motivo = 'mao', pk = null, porque = null } = {}) {
    i = Math.max(0, Math.min(deck.slides.length - 1, i));
    const n = palavras(barra.texto).length;
    if (i === atual) {
      if (motivo !== 'mao') { corte = pk ? pk.N : n; }
      return false;
    }
    const de = atual;
    if (visitas[de] > 0) avisarFaltou(de);
    atual = i; versao++;
    // speech already decided does not count again; on a subject jump, it also counts for the new slide
    const N = pk ? pk.N : n;
    corte = N;
    inicioSlide = motivo === 'assunto' && pk ? Math.max(pk.ini, N - SALTO) : N;
    visitas[i] = visitas[i] || 0;
    mostrarSlide(i, de);
    marcarFilme(); marcarProbs();
    anuncio.textContent = `Slide ${i + 1} of ${deck.slides.length}: ${deck.slides[i].titulo}`;
    som.whoosh();
    if (porque) mostrarSelo(...porque);
    if (motivo === 'assunto') querDeNovo = true;   // the same speech lights the topics of the new slide
    agendar();
    return true;
  }

  function mostrarSelo(ic, texto, tom = '') {
    selo.innerHTML = '';
    selo.append(el('span', { class: 'ic', text: ic }), el('span', { class: 'tx', text: texto }));
    selo.className = 'ss-selo on ' + tom;
    clearTimeout(tSelo); tSelo = setTimeout(() => selo.classList.remove('on'), 3200);
  }

  function avisarFaltou(i) {
    const s = deck.slides[i], ac = acesos[i] || new Set();
    const falta = s.topicos.filter((_, j) => !ac.has(j));
    if (!falta.length) return;
    faltouEl.innerHTML = '';
    faltouEl.append(el('span', { class: 'ic', text: '⚠️' }), el('span', { class: 'tx' }, [el('b', { text: 'Still to cover: ' }), `${falta[0]}${falta.length > 1 ? ` (and ${falta.length - 1} more)` : ''}`, el('em', { text: ` · slide ${i + 1}` })]));
    faltouEl.classList.add('on');
    clearTimeout(tFaltou); tFaltou = setTimeout(() => faltouEl.classList.remove('on'), 5200);
  }

  // ---------- talk to Jev (one call at a time, always with the newest speech) ----------
  function pedir() { querDeNovo = true; agendar(); }
  function agendar() {
    if (voando || timerEnvio || !querDeNovo) return;
    timerEnvio = setTimeout(enviar, Math.max(0, ultimoEnvio + INTERVALO - Date.now()));
  }

  function pacote() {
    const w = palavras(barra.texto), N = w.length;
    if (corte > N) corte = N;
    if (inicioSlide > N) inicioSlide = N;
    const ini = Math.max(corte, N - JANELA);
    const recentes = w.slice(ini).join(' ');
    const noSlide = w.slice(Math.max(inicioSlide, N - NO_SLIDE)).join(' ');
    const apagados = deck.slides[atual].topicos.map((_, j) => j).filter((j) => !acesos[atual].has(j));
    if (!recentes && !(noSlide && apagados.length)) return null;
    const dados = { atual, fala_recente: recentes, fala_no_slide: noSlide, topicos: noSlide ? apagados : [] };
    if (deck.id === 'proprio') dados.deck = { titulo: deck.titulo, slides: deck.slides.map((s) => ({ titulo: s.titulo, topicos: s.topicos })) };
    else dados.deck_id = deck.id;
    if (!recentes && !dados.topicos.length) return null;
    // complete sentence = the recognizer already closed everything (no "partial" piece still changing)
    const completo = barra.texto.trim() === barra.final.trim();
    return { N, ini, nRec: N - ini, atual, versao, completo, deckId: deck.id, dados, assinatura: `${deck.id}|${atual}|${recentes}|${noSlide}|${dados.topicos.join(',')}` };
  }

  async function enviar() {
    timerEnvio = null;
    if (voando || !querDeNovo) return;
    querDeNovo = false;
    const pk = pacote();
    if (!pk || pk.assinatura === ultimaAssinatura) return;
    ultimaAssinatura = pk.assinatura;
    voando = true; ultimoEnvio = Date.now(); raiz.classList.add('pensando');
    visitas[atual] = Math.max(visitas[atual] || 0, pk.N - inicioSlide);
    let r = null;
    try {
      r = await api.jev('ouvir', pk.dados, `"${(pk.dados.fala_recente || pk.dados.fala_no_slide).slice(-38)}"`);
    } catch (e) {
      if (e && e.status === 429) ultimoEnvio = Date.now() + 2500;   // hit the limit: breathe before the next one
    } finally {
      voando = false; raiz.classList.remove('pensando');
    }
    if (r && pk.versao === versao && pk.deckId === deck.id) aplicar(r, pk);
    agendar();
  }

  // the switch rule (the same measured with Jev): specific request > another slide's subject > next / back
  function decidirTroca(r, pk) {
    const S = r.slide, P = r.pedido;
    if (!S || !P) return null;
    const n = deck.slides.length;
    const sl = Object.entries(S.probabilities).sort((a, b) => b[1] - a[1]);
    const pd = Object.entries(P.probabilities).sort((a, b) => b[1] - a[1]);
    const [top, p1] = sl[0], [ptop, pp] = pd[0];
    const dentro = (i) => (Number.isInteger(i) && i >= 0 && i < n ? i : -1);   // closed list, checked here too
    const idx = top === 'manter' ? -1 : dentro(+top.slice(1) - 1);
    const alvoPedido = dentro(ptop.startsWith('ir_s') ? +ptop.slice(4) - 1 : { inicio: 0, resumo: n - 1, avancar: Math.min(n - 1, pk.atual + 1), voltar: Math.max(0, pk.atual - 1) }[ptop]);
    // in the summary the person recaps each slide: from there, only leave by subject with very high confidence
    const limiar = layoutDe(pk.atual) === 'resumo' ? (L.saidaResumo || 0.9) : L.slide;
    const d = { S, top, p1, p2: sl[1] ? sl[1][1] : 0, seg: sl[1] ? sl[1][0] : null, ptop, pp, idx, alvoPedido, limiar, tipo: 'fica' };
    const pManter = S.probabilities.manter || 0;
    const proposta = idx >= 0 && idx !== pk.atual && p1 >= limiar && pManter < (L.manterMax ?? 1) && pk.nRec >= L.minimoPalavras;
    if (alvoPedido >= 0 && pp >= L.pedido && (ptop.startsWith('ir_s') || ptop === 'inicio' || ptop === 'resumo')) d.tipo = 'pedido';
    // asked for a slide by name and the subject points to the same slide: both questions agree
    else if (ptop.startsWith('ir_s') && alvoPedido >= 0 && alvoPedido !== pk.atual && idx === alvoPedido && pp >= L.concorda && p1 >= L.concorda) d.tipo = 'pedido';
    // by subject, only with the complete sentence (the recognizer already closed what it heard) and low chance of "manter". Measured on
    // screen: "meu tio responde tudo com áudio de sete minutos," cut at commas went to slide 2 with 79–85%, twice // i18n-exempt: Portuguese speech fixture
    // in a row; whole, the joke gave 73% with 27% for manter (touches slide 2's subject, but it is a joke). Mid
    // sentence, only "almost" appears in the panel.
    else if (proposta && pk.completo) d.tipo = 'assunto';
    else if (proposta) d.tipo = 'quase';
    else if (alvoPedido >= 0 && pp >= L.pedido && (ptop === 'avancar' || ptop === 'voltar')) d.tipo = 'relativo';
    return d;
  }

  function aplicar(r, pk) {
    const d = decidirTroca(r, pk);
    // 1) topics of the slide that was on screen (light up and stay lit). When the new speech is from another slide (switch or
    //    almost switch by subject), it lights nothing on the outgoing slide (measured: "cola o contrato no chat" // i18n-exempt: Portuguese speech fixture
    //    lit «exemplo» on slide 2 in the same call that jumped to 5). // i18n-exempt: Portuguese speech fixture
    if (!d || (d.tipo !== 'assunto' && d.tipo !== 'quase')) {
      let novos = 0;
      for (const [k, a] of Object.entries(r)) {
        if (!/^t\d+$/.test(k) || !a || a.noul == null || a.noul < L.topico) continue;
        const j = +k.slice(1);
        if (!acesos[pk.atual].has(j)) { acesos[pk.atual].add(j); novos++; }
      }
      if (novos) {
        pintarTopicos(pk.atual); marcarFilme();
        const tot = deck.slides[pk.atual].topicos.length;
        if (tot && acesos[pk.atual].size === tot) {   // talked about everything: the slide celebrates
          som.acerto();
          mostrarSelo('✅', `Slide ${pk.atual + 1} complete: you covered everything`, 'completo');
          moldura.classList.remove('festa'); void moldura.offsetWidth; moldura.classList.add('festa');
        } else som.tique();
      }
    }
    if (!d) return;
    // 2) the panel shows the odds for each slide
    desenharProbs(d.S.probabilities);
    // 3) the switch
    const { top, p1, ptop, pp, idx, alvoPedido, limiar } = d;
    const pct = (v) => fmt.pct(Math.min(v, 0.99));
    const detalhe = `subject: ${top === 'manter' ? 'none' : 'slide ' + top.slice(1)} ${pct(p1)} · request: ${PEDIDO_CURTO[ptop] || 'slide ' + (alvoPedido + 1)} ${pct(pp)}`;
    if (d.tipo === 'pedido' || d.tipo === 'relativo') {
      const [ic, tx] = ptop.startsWith('ir_s') ? ['🎯', `You asked: slide ${alvoPedido + 1}`] : PEDIDO_TXT[ptop];
      const titulo = ptop.startsWith('ir_s') ? `Asked for slide ${alvoPedido + 1}` : `${PEDIU[ptop]}: slide ${alvoPedido + 1}`;
      if (irPara(alvoPedido, { motivo: 'pedido', pk, porque: [ic, `${tx} · ${pct(pp)}`, 'pedido'] })) mostrarDecisao(ic, titulo, detalhe, 'pedido');
      else {
        corte = pk.N;   // the request was heard: it does not count again
        mostrarDecisao(ic, ptop === 'avancar' ? 'This is already the last slide' : ptop === 'voltar' ? 'This is already the first slide' : `${titulo} (already on it)`, detalhe);
      }
      return;
    }
    if (d.tipo === 'assunto') {
      const s = deck.slides[idx];
      irPara(idx, { motivo: 'assunto', pk, porque: ['⚡', `You talked about «${s.titulo}» · ${pct(p1)}`, 'assunto'] });
      mostrarDecisao('⚡', `Jumped to slide ${idx + 1}`, `you talked about «${s.titulo}» · ${pct(p1)}`, 'assunto');
      return;
    }
    // stayed: explains why
    const outro = d.seg && d.seg !== 'manter' && d.seg !== 's' + (pk.atual + 1) && d.p2 >= 0.25 ? +d.seg.slice(1) : 0;
    if (d.tipo === 'quase') mostrarDecisao('⏳', `Almost: slide ${idx + 1} (${pct(p1)})`, 'wait for the sentence to end before switching', 'duvida');
    else if (top === 'manter' && p1 >= 0.5) mostrarDecisao('💬', 'Loose chat: the slide stays', detalhe, 'fica');
    else if (idx === pk.atual && outro) mostrarDecisao('🤔', `Unsure between slide ${idx + 1} and ${outro}: stays`, detalhe, 'duvida');
    else if (idx === pk.atual) mostrarDecisao('🎯', `You are on the subject of slide ${idx + 1}`, detalhe, 'fica');
    else if (idx >= 0) mostrarDecisao('✋', `Stayed: slide ${idx + 1} only with ${pct(p1)}`, `only switches above ${fmt.pct(limiar)} · ${detalhe}`, 'duvida');
    else mostrarDecisao('💬', 'The slide stays', detalhe, 'fica');
  }

  // ---------- decks ----------
  function prepararDeck(d) {
    deck = d;
    acesos = d.slides.map(() => new Set());
    visitas = d.slides.map(() => 0);
    ajuste.clear();
    atual = 0; versao++; corte = 0; inicioSlide = 0; ultimaAssinatura = '';
    raiz.dataset.deck = d.id;
    cena.innerHTML = '';
    mostrarSlide(0, null);
    montarFilme(); montarProbs(); desenharProbs(null);
    trocarExemplos(EXEMPLOS[d.id] || EXEMPLOS.proprio);
    mostrarDecisao('🎙️', 'Speak and the slide follows you', 'Change subject, tell a joke, say "next".');
  }
  function deckProprio(md) {
    const slides = lerMarkdown(md);
    if (slides.length < 2) return null;
    return { id: 'proprio', titulo: slides[0].titulo, curto: 'Your deck', emoji: slides[0].emoji || '🎤', slides: slides.map((s, i) => ({ ...s, kicker: i === 0 ? 'Your deck' : `Slide ${i + 1}` })) };
  }
  function usarDeck(id, md, { lembrar = true } = {}) {
    const d = id === 'proprio' ? deckProprio(md) : DECKS[id];
    if (!d) return false;
    if (lembrar) guardar(CHAVE_DECK, id);
    if (lembrar && id === 'proprio') guardar(CHAVE_MD, md);
    barra.limpar();
    prepararDeck(d);
    return true;
  }
  function recomecar(avisar) {
    barra.limpar();
    prepararDeck(deck);
    if (avisar) toast('Back to the cover. The topics were cleared.');
  }
  // the voice bar examples change with the deck (buttons go through the same microphone path)
  function trocarExemplos(lista) { barra.exemplos(lista); }

  function abrirDecks() {
    if (raiz.classList.contains('ss-cheia')) alternarCheia();
    const md = ler(CHAVE_MD) || EXEMPLO_MD;
    const erro = el('p', { class: 'ss-m-erro', role: 'alert' });
    const campo = el('textarea', { class: 'ss-m-campo', rows: '11', spellcheck: 'false', 'aria-label': 'Your deck in markdown' });
    campo.value = md;
    let janela = null;
    const cartao = (d) => el('button', { class: 'ss-m-deck' + (deck && deck.id === d.id ? ' atual' : ''), type: 'button', onclick: () => { usarDeck(d.id); janela.fechar(); } }, [
      el('span', { class: 'emo', text: d.emoji }), el('span', { class: 'tx' }, [el('b', { text: d.titulo }), el('span', { text: `${d.slides.length} slides · ${d.slides.reduce((s, x) => s + x.topicos.length, 0)} topics` })]),
    ]);
    const conteudo = el('div', { class: 'ss-m' }, [
      el('p', { class: 'ss-m-t', text: 'Ready-made decks to present off the cuff' }),
      el('div', { class: 'ss-m-decks' }, Object.values(DECKS).map(cartao)),
      el('p', { class: 'ss-m-t', text: '📝 Paste your deck' }),
      el('p', { class: 'ss-m-ajuda', html: 'A line <code># Title</code> opens each slide; each <code>- topic</code> below is a topic that lights up when you talk about it. Up to 12 slides with up to 5 topics each. An emoji at the start of the title becomes the slide picture. Stored only in this browser.' }),
      campo, erro,
      el('div', { class: 'ss-m-acoes' }, [
        el('button', { class: 'mj-btn mj-btn--primario', type: 'button', onclick: () => { if (usarDeck('proprio', campo.value)) janela.fechar(); else erro.textContent = 'I need at least 2 slides: start each one with a "# Title" line.'; } }, ['Present my deck']),
        el('button', { class: 'mj-btn', type: 'button', onclick: () => { campo.value = EXEMPLO_MD; erro.textContent = ''; } }, ['See an example']),
      ]),
    ]);
    janela = modal('Choose the deck', conteudo, { largo: true });
  }

  // ---------- full screen ----------
  function entrarCheia() {
    raiz.classList.add('ss-cheia');
    vagaFitaCheia.append(api.fita.no);
    btCheia.querySelector('.tx').textContent = 'Exit full screen';
  }
  function sairCheia() {
    raiz.classList.remove('ss-cheia');
    vagaFita.append(api.fita.no);
    btCheia.querySelector('.tx').textContent = 'Full screen';
  }
  async function alternarCheia() {
    if (raiz.classList.contains('ss-cheia')) {
      sairCheia();
      if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
    } else {
      entrarCheia();
      try { if (raiz.requestFullscreen && !document.fullscreenElement) await raiz.requestFullscreen(); } catch { /* no permission: stays in page full screen */ }
    }
  }
  document.addEventListener('fullscreenchange', () => { if (!document.fullscreenElement && raiz.classList.contains('ss-cheia')) sairCheia(); });

  // keyboard and slide clicker (arrows, PageUp/PageDown, Home/End, F)
  document.addEventListener('keydown', (e) => {
    const t = e.target;
    if (e.altKey || e.ctrlKey || e.metaKey || (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)))) return;
    if (document.querySelector('.mj-modal-fundo, .mj-gaveta.aberta')) return;
    const mapa = { ArrowRight: atual + 1, ArrowDown: atual + 1, PageDown: atual + 1, ArrowLeft: atual - 1, ArrowUp: atual - 1, PageUp: atual - 1, Home: 0, End: deck.slides.length - 1 };
    if (e.key in mapa) { e.preventDefault(); irPara(mapa[e.key], { motivo: 'mao' }); return; }
    if (e.key === 'f' || e.key === 'F') { e.preventDefault(); alternarCheia(); return; }
    if (e.key === 'Escape' && raiz.classList.contains('ss-cheia') && !document.fullscreenElement) sairCheia();
  });

  // ---------- start ----------
  const salvo = ler(CHAVE_DECK);
  if (!(salvo && usarDeck(salvo, ler(CHAVE_MD)))) usarDeck('erros-ia');
  if (document.fonts && document.fonts.ready) document.fonts.ready.then(() => { ajuste.clear(); }).catch(() => {});

  // ---------- demo ----------
  async function esperarJev(sinal) {
    await sleep(160, sinal);
    for (let i = 0; i < 40 && (voando || timerEnvio || querDeNovo); i++) await sleep(100, sinal);
  }
  async function tocar(sinal) {
    const antes = deck.id;   // the demo uses the 5-mistakes deck; at the end (or if stopped) it returns to the deck you had
    if (raiz.classList.contains('ss-cheia')) alternarCheia();
    usarDeck('erros-ia', null, { lembrar: false });
    try {
      await sleep(900, sinal);
      for (const fala of DEMO) {
        await barra.simular(fala, { sinal });
        await esperarJev(sinal);
        await sleep(650, sinal);
      }
      await sleep(3200, sinal);
    } finally {
      if (!(antes !== 'erros-ia' && usarDeck(antes, ler(CHAVE_MD), { lembrar: false }))) recomecar(false);
      barra.dica('Your turn: press the microphone and present. The slide follows you.');
    }
  }

  return { tocar };
}
