// Jev Guesses It: the guess race, guess card, and categories light up as you speak.
// Each pause makes ONE request (the "guess" move); an item's probability = category probability × item probability.

// Responses are matched without accents: "yes", "got it", "that's it"... and "no", "wrong", "not it"...
const SIM = /(^|[^a-z])(yes|got it|that's it|thats it|correct|right|exactly|acertou|isso|exato|sim)([^a-z]|$)/;
const NAO = /^\W*(no|wrong|nope|not it|não é|nao|errou|errado)([^a-z]|$)/;

// Demo script: the target, clues, and the person's responses.
const ROTEIRO = [
  { alvo: 'pinguim', pistas: ['It is an animal that lives on ice.', 'It cannot fly.', 'And it looks like it is wearing a tuxedo.'] },
  { alvo: 'helicoptero', pistas: ['It is a vehicle that flies.', 'But it has no wings.', 'It has a huge rotor on top and stays still in the air.'] },
  { alvo: 'brigadeiro', pistas: ['It is a sweet food.', 'Small and round.', 'It is at every birthday party, made of chocolate with sprinkles.'] },
];

const semAcento = (s) => String(s).toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');

export async function montar(api) {
  const { area, spec, ui, som } = api;
  const { el, esc, fmt, sleep } = ui;
  const CAT = spec.catalogo;
  const L = spec.limiar;
  const ITEM = {};
  for (const c of CAT) for (const [id, nome, emoji] of c.itens) ITEM[id] = { id, nome, emoji, cat: c.id };
  const perguntar = api.ultima();

  // ---------- state ----------
  let fase = 'ouvindo';       // listening · guessed · correct
  let jaErrou = [];           // IDs the person rejected in this round
  let palpite = null;         // item Jev guessed
  let textoNoPalpite = '';    // what had been said when Jev guessed
  let rodada = 1, acertos = 0, palavrasAteAcertar = [];
  let emVoo = 0;              // pending requests (the demo waits for them)
  let ultimaLista = [];
  const linhas = new Map();   // ID → guess-race row

  // ---------- screen ----------
  const raiz = el('div', { class: 'ad' });
  const corrida = el('ol', { class: 'ad-corrida', 'aria-label': 'Most likely guesses' });
  const cats = el('div', { class: 'ad-cats' });
  const tiles = {};
  for (const c of CAT) {
    const t = el('div', { class: 'ad-cat' }, [el('span', { class: 'ic', text: c.icone }), el('span', { class: 'nm', text: c.rotulo }), el('span', { class: 'pc mj-num', text: '' }), el('i', { class: 'br' })]);
    tiles[c.id] = t; cats.append(t);
  }
  const orbe = el('div', { class: 'ad-orbe' }, [el('span', { class: 'emo', text: '🔮' })]);
  const rotulo = el('p', { class: 'ad-rotulo', text: 'Think of something' });
  const nome = el('h2', { class: 'ad-nome', text: 'and describe it without naming it' });
  const certeza = el('p', { class: 'ad-certeza mj-num', text: '' });
  const btSim = el('button', { class: 'ad-bt sim', type: 'button', onclick: () => confirmar(true) }, ['✅ Got it']);
  const btNao = el('button', { class: 'ad-bt nao', type: 'button', onclick: () => confirmar(false) }, ['❌ Not it']);
  const btNova = el('button', { class: 'ad-bt nova', type: 'button', onclick: () => novaRodada() }, ['Next round →']);
  const acoes = el('div', { class: 'ad-acoes' }, [btSim, btNao, btNova]);
  const aviso = el('p', { class: 'ad-aviso', role: 'status' });
  const cartao = el('section', { class: 'ad-cartao fase-ouvindo' }, [rotulo, orbe, nome, certeza, acoes, aviso]);
  const confete = el('div', { class: 'ad-confete', 'aria-hidden': 'true' });
  const hist = el('ol', { class: 'ad-hist', 'aria-label': 'Rounds Jev guessed correctly' });
  const placar = el('div', { class: 'ad-placar' }, [
    el('span', {}, ['Round ', el('b', { class: 'mj-num', id: 'ad-rod', text: '1' })]),
    el('span', {}, ['Jev guessed ', el('b', { class: 'mj-num', id: 'ad-ac', text: '0' }), ' correctly']),
    el('span', { class: 'ad-media' }, ['average ', el('b', { class: 'mj-num', id: 'ad-med', text: '—' }), ' words']),
  ]);

  const barra = api.voz.barraVoz({
    exemplos: [
      { rotulo: '🐧 ice animal', texto: 'It is an animal that lives on ice. It cannot fly. And it looks like it is wearing a tuxedo.' },
      { rotulo: '🚁 flies without wings', texto: 'It is a vehicle that flies. But it has no wings. It has a huge rotor on top.' },
      { rotulo: '🍫 party treat', texto: 'It is a sweet food, small and round, from birthday parties.' },
      { rotulo: '🧛 afraid of garlic', texto: 'It is not real. It sleeps in a coffin and is afraid of garlic.' },
    ],
    dica: 'Press the microphone and describe something without naming it',
    placeholder: 'Or type a clue and press Enter',
    onPausa: (texto) => aoFalar(texto),
    onExemplo: () => { if (barra.texto || fase !== 'ouvindo') novaRodada(); },   // Each sample describes a new thing.
  });

  raiz.append(
    el('div', { class: 'ad-palco' }, [
      el('section', { class: 'ad-painel ad-esq' }, [el('header', {}, [el('h3', { text: 'Guess race' }), el('span', { class: 'mj-num ad-total', text: `${Object.keys(ITEM).length} guesses in play` })]), corrida, hist]),
      el('div', { class: 'ad-centro' }, [el('div', { class: 'ad-fita' }, [api.fita.no]), cartao, confete]),
      el('section', { class: 'ad-painel ad-dir' }, [el('header', {}, [el('h3', { text: 'What kind of thing?' })]), cats, placar, api.som.botao(el)]),
    ]),
    el('div', { class: 'ad-voz' }, [barra.no]),
  );
  area.append(raiz);
  desenharCorrida([]);

  // ---------- conversation with Jev ----------
  function palavras(t) { return (String(t).match(/[\p{L}\p{N}]+/gu) || []).length; }

  async function aoFalar(texto) {
    if (fase === 'acertou') return;
    if (fase === 'arriscou') {
      const novo = texto.slice(textoNoPalpite.length).trim();
      if (!novo) return;
      const t = semAcento(novo);
      if (SIM.test(t) && !NAO.test(t)) return confirmar(true);
      if (NAO.test(t)) return confirmar(false);
      if (palavras(novo) < 4) return;   // Not enough information yet; wait for more.
      // The person kept describing the item, so return the guess to the race.
      fase = 'ouvindo'; palpite = null; atualizarFase();
    }
    if (palavras(texto) < 2) return;
    vigiarNome(texto);
    emVoo++;
    let r;
    try {
      r = await perguntar('palpite', { descricao: texto, ja_errou: jaErrou.map((id) => ITEM[id].nome), ja_errou_ids: jaErrou }, `"${texto.slice(-38)}"`);
    } catch { r = null; } finally { emVoo--; }
    if (!r || fase === 'acertou') return;
    aplicar(r, texto);
  }

  function combinar(r) {
    const pc = (r.categoria && r.categoria.probabilities) || {};
    const lista = [];
    for (const c of CAT) {
      const a = r['c_' + c.id]; if (!a) continue;
      for (const [id, p] of Object.entries(a.probabilities || {})) if (id !== 'nenhum' && ITEM[id]) lista.push({ ...ITEM[id], p: (pc[c.id] || 0) * p });
    }
    lista.sort((a, b) => b.p - a.p);
    return { pc, lista };
  }

  function aplicar(r, texto) {
    const { pc, lista } = combinar(r);
    ultimaLista = lista;
    desenharCorrida(lista.filter((x) => x.p >= 0.005).slice(0, 8));
    desenharCats(pc);
    const [a, b] = lista;
    const n = palavras(texto);
    if (fase === 'ouvindo' && a && a.p >= L.arriscar && a.p >= (b ? b.p : 0) * L.folga && n >= L.minimoPalavras) {
      fase = 'arriscou'; palpite = a; textoNoPalpite = texto;
      som.ding();
      mostrarPalpite(a, 'arriscou');
    } else if (fase === 'ouvindo') {
      if (a && a.p >= 0.3) mostrarPalpite(a, 'palpite');
      else {
        const [ct, pct] = Object.entries(pc).filter(([k]) => k !== 'nao_sei').sort((x, y) => y[1] - x[1])[0] || [];
        const c = CAT.find((x) => x.id === ct);
        if (c && pct >= 0.6) mostrarPensando(`I know: ${c.rotulo.toLowerCase()}…`, c.icone, 'but which one? Give me another clue!');
        else mostrarPensando('Hmm…', '🤔', 'give me another clue');
      }
    }
  }

  function mostrarPensando(r1, emo, r2) {
    rotulo.textContent = r1; nome.textContent = r2; certeza.textContent = '';
    trocarEmoji(emo); orbe.style.setProperty('--p', '0');
    cartao.className = 'ad-cartao fase-pensando';
  }

  function mostrarPalpite(it, tipo) {
    rotulo.textContent = tipo === 'arriscou' ? 'I think it is…' : 'Could it be…';
    nome.textContent = it.nome;
    certeza.textContent = `${fmt.pct(it.p)} confidence`;
    trocarEmoji(it.emoji);
    orbe.style.setProperty('--p', it.p.toFixed(3));
    cartao.className = 'ad-cartao fase-' + tipo;
    aviso.textContent = tipo === 'arriscou' ? 'Say "got it" or "not it", or use the buttons' : '';
  }

  function trocarEmoji(e) {
    const atual = orbe.querySelector('.emo');
    if (atual.textContent === e) return;
    const novo = el('span', { class: 'emo entra', text: e });
    atual.classList.add('sai'); setTimeout(() => atual.remove(), 260);
    orbe.append(novo);
  }

  function atualizarFase() { cartao.classList.toggle('fase-arriscou', fase === 'arriscou'); }

  function confirmar(acertou) {
    if (fase !== 'arriscou' || !palpite) return;
    if (acertou) {
      fase = 'acertou';
      acertos++;
      const n = palavras(textoNoPalpite); palavrasAteAcertar.push(n);
      rotulo.textContent = 'I got it!';
      nome.textContent = `It is ${palpite.nome}!`;
      certeza.textContent = `with ${n} ${n === 1 ? 'word' : 'words'} · ${fmt.pct(palpite.p)} confidence`;
      cartao.className = 'ad-cartao fase-acertou';
      aviso.textContent = '';
      som.acerto(); soltarConfete();
      document.getElementById('ad-ac').textContent = acertos;
      hist.prepend(el('li', {}, [el('span', { class: 'emo', text: palpite.emoji }), el('span', { class: 'nm', text: palpite.nome }), el('span', { class: 'mj-num', text: `${n} ${n === 1 ? 'word' : 'words'}` })]));
      while (hist.children.length > 4) hist.lastChild.remove();
      document.getElementById('ad-med').textContent = fmt.num(palavrasAteAcertar.reduce((s, x) => s + x, 0) / palavrasAteAcertar.length, 1);
    } else {
      som.erro();
      jaErrou.push(palpite.id);
      aviso.textContent = `Got it: not ${palpite.nome}. Keep describing…`;
      const recusado = palpite;
      fase = 'ouvindo'; palpite = null;
      mostrarPensando(`It is not ${recusado.nome}…`, '🙃', 'give me another clue');
      // Ask again without the rejected item.
      const t = barra.texto; if (t) setTimeout(() => aoFalar(t + ' '), 60);
    }
  }

  function novaRodada() {
    fase = 'ouvindo'; jaErrou = []; palpite = null; textoNoPalpite = '';
    if (cartao.classList.contains('fase-acertou')) rodada++;
    document.getElementById('ad-rod').textContent = rodada;
    barra.limpar();
    rotulo.textContent = 'Think of something'; nome.textContent = 'and describe it without naming it'; certeza.textContent = ''; aviso.textContent = '';
    trocarEmoji('🔮'); orbe.style.setProperty('--p', '0');
    cartao.className = 'ad-cartao fase-ouvindo';
    desenharCorrida([]); desenharCats({});
  }

  // "You said the name!" — keep it playful without ending the round.
  function vigiarNome(texto) {
    const t = ' ' + semAcento(texto).replace(/[^a-z0-9 -]/g, ' ') + ' ';
    const dito = Object.values(ITEM).find((it) => {
      const n = semAcento(it.nome.replace(/\s*\(.*\)/, ''));
      return n.length > 2 && t.includes(' ' + n + ' ');
    });
    aviso.textContent = dito && fase === 'ouvindo' ? `🙊 You said "${dito.nome}"! That makes it too easy…` : (fase === 'ouvindo' ? '' : aviso.textContent);
  }

  // ---------- guess race (rows animate into their new positions) ----------
  function desenharCorrida(top) {
    const antes = new Map([...linhas].map(([id, n]) => [id, n.getBoundingClientRect().top]));
    const ids = top.map((x) => x.id);
    for (const [id, n] of linhas) if (!ids.includes(id)) { n.classList.add('sai'); setTimeout(() => n.remove(), 280); linhas.delete(id); }
    if (!top.length && !corrida.querySelector('.ad-vazio')) corrida.append(el('li', { class: 'ad-vazio', text: 'Guesses will appear here as soon as you start describing something.' }));
    if (top.length) corrida.querySelectorAll('.ad-vazio').forEach((n) => n.remove());
    top.forEach((it, i) => {
      let n = linhas.get(it.id);
      if (!n) {
        n = el('li', { class: 'ad-linha entra' }, [el('span', { class: 'emo', text: it.emoji }), el('span', { class: 'nm', text: it.nome }), el('span', { class: 'pc mj-num' }), el('i', { class: 'br' })]);
        linhas.set(it.id, n);
      }
      n.style.setProperty('--p', Math.max(0.01, it.p).toFixed(3));
      n.querySelector('.pc').textContent = it.p >= 0.995 ? '99%' : it.p < 0.01 ? '<1%' : fmt.pct(it.p);
      n.classList.toggle('lider', i === 0 && it.p >= 0.3);
      corrida.append(n);
    });
    // FLIP: each row slides from its previous position to its new one.
    for (const [id, n] of linhas) {
      const a = antes.get(id); if (a == null) continue;
      const d = a - n.getBoundingClientRect().top;
      if (Math.abs(d) < 1) continue;
      n.animate([{ transform: `translateY(${d}px)` }, { transform: 'none' }], { duration: 420, easing: 'cubic-bezier(.2,.8,.2,1)' });
    }
  }

  function desenharCats(pc) {
    const top = Object.entries(pc).filter(([k]) => k !== 'nao_sei').sort((a, b) => b[1] - a[1])[0];
    for (const c of CAT) {
      const p = pc[c.id] || 0, t = tiles[c.id];
      t.style.setProperty('--p', p.toFixed(3));
      t.querySelector('.pc').textContent = p >= 0.01 ? fmt.pct(p) : '';
      t.classList.toggle('acesa', !!top && top[0] === c.id && p >= 0.5);
    }
  }

  function soltarConfete() {
    if (ui.reduzMovimento) return;
    confete.innerHTML = '';
    const cores = ['#ff4fa3', '#ffc93c', '#5eead4', '#a78bfa', '#fb7185', '#fde047'];
    for (let i = 0; i < 46; i++) {
      const s = el('i', {});
      s.style.setProperty('--x', (Math.random() * 2 - 1).toFixed(2));
      s.style.setProperty('--r', Math.round(Math.random() * 720 - 360) + 'deg');
      s.style.setProperty('--d', (0.9 + Math.random() * 0.9).toFixed(2) + 's');
      s.style.background = cores[i % cores.length];
      s.style.left = (30 + Math.random() * 40) + '%';
      confete.append(s);
    }
    setTimeout(() => { confete.innerHTML = ''; }, 2200);
  }

  // ---------- demo ----------
  async function esperarJev(sinal) {
    await sleep(120, sinal);
    for (let i = 0; i < 40 && emVoo > 0; i++) await sleep(100, sinal);
  }

  async function tocar(sinal) {
    for (const r of ROTEIRO) {
      novaRodada();
      await sleep(700, sinal);
      for (const pista of r.pistas) {
        await barra.simular(pista, { sinal });
        await esperarJev(sinal);
        await sleep(650, sinal);
        if (fase === 'arriscou') {
          const certo = palpite && palpite.id === r.alvo;
          await sleep(500, sinal);
          await barra.simular(certo ? 'Got it!' : 'Not it.', { sinal });
          await esperarJev(sinal);
          if (fase === 'arriscou') confirmar(certo);
          if (certo) break;
          await sleep(500, sinal);
        }
      }
      await sleep(2300, sinal);
    }
    novaRodada();
  }

  return { tocar };
}
