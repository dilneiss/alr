// Shared shell of the Jev models: builds the page from app.config.mjs and hands it to the right engine.
// Motores: fluxo · aovivo · conversa · agente · pares · provas · laboratorio
import { el, esc, fmt, toast, modal, jsonCor, listaOpcoes, listaNiveis, sleep } from './ui.js';

const BOLT = '<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M13 2 3 14h7l-1 8 10-12h-7l1-8z"/></svg>';
const MARCA_TIPO = { choice: '◉', score: '▮▮▯', noul: '◐' };
const NOME_TIPO = { choice: 'choice', score: 'scale', noul: 'yes or no' };

export async function iniciar(spec) {
  const hosted = !!window.MJ_HOSTED;
  const params = new URLSearchParams(location.search);
  document.title = `${spec.titulo} · Jev`;
  aplicarTema(spec);

  // ---------- metrics and inspector ----------
  const metricas = { chamadas: 0, decisoes: 0, custo: 0, custoProfessor: 0, motor: null, ultima: null, latencias: [] };
  const chamadas = [];
  let gaveta = null;

  // ---------- topo ----------
  const elLat = el('b', { text: '—' }), elDec = el('b', { text: '0' }), elCusto = el('b', { text: 'US$ 0' });
  const btPlay = el('button', { class: 'mj-btn mj-btn--play', type: 'button', title: 'Run the automatic demonstration' }, [el('span', { class: 'ic', text: '▶' }), el('span', { class: 'tx', text: 'See it working' })]);
  const btInsp = el('button', { class: 'mj-btn mj-btn--ghost', type: 'button', title: 'See exactly what Jev received and answered', onclick: () => abrirInspetor() }, ['🔍 ', el('span', { class: 'mj-some-celular', text: 'What Jev sees' })]);
  const btAdapte = el('button', { class: 'mj-btn mj-btn--ghost', type: 'button', title: 'How to download and adapt this app to your case', onclick: () => abrirAdapte() }, ['🛠 ', el('span', { class: 'mj-some-celular', text: 'Adapt' })]);
  const acoes = [btPlay, btInsp, btAdapte];
  // stage apps (full screen): the description and the decisions go into a button, so the stage fills the window
  if (spec.motor === 'palco') acoes.splice(1, 0, el('button', { class: 'mj-btn mj-btn--ghost', type: 'button', title: 'O que este app faz e como o Jev decide', onclick: () => abrirComo() }, ['ℹ️ ', el('span', { class: 'mj-some-celular', text: 'Como funciona' })]));
  if (hosted && !window.MJ_KIT) acoes.push(el('a', { class: 'mj-btn mj-btn--ghost', href: `../_baixar/${spec.id}.zip`, download: `${spec.id}.zip`, title: 'Download this app code (it runs on your computer with your OpenRouter key)' }, ['⬇ ', el('span', { class: 'mj-some-celular', text: 'Download' })]));
  const topo = el('header', { class: 'mj-topo' }, [
    el('a', { class: 'mj-marca', href: hosted ? '/' : './', title: hosted ? 'All Jev apps' : spec.titulo }, [el('span', { class: 'mj-logo', html: BOLT + 'JEV' })]),
    el('div', { class: 'mj-titulo' }, [el('span', { class: 'mj-emoji', text: spec.emoji || '⚡' }), el('div', {}, [el('h1', { text: spec.titulo }), el('p', { text: spec.resumo || '' })])]),
    el('span', { class: 'mj-esp' }),
    el('div', { class: 'mj-acoes' }, acoes),
    el('div', { class: 'mj-metricas' }, [
      el('span', { class: 'mj-metrica', title: 'Latency of the last call to Jev' }, [el('span', { class: 'r', text: 'last' }), elLat]),
      el('span', { class: 'mj-metrica', title: 'Questions Jev answered on this page' }, [el('span', { class: 'r', text: 'decisions' }), elDec]),
      el('span', { class: 'mj-metrica', title: 'Accrued cost: local ALR is free; JEV charges per decision on OpenRouter', id: 'mj-metrica-custo' }, [el('span', { class: 'r', text: 'cost' }), elCusto]),
    ]),
  ]);

  // ---------- faixa "como o Jev decide aqui" ----------
  const ctxBase = typeof spec.contexto === 'function' ? spec.contexto() : (spec.contexto || {});
  const faixa = el('section', { class: 'mj-faixa' }, [
    el('div', { class: 'mj-faixa-txt' }, [
      el('p', { class: 'mj-desc', html: spec.descricao ? esc(spec.descricao) : '' }),
      el('div', { class: 'mj-marcas' }, (spec.marcas || []).map((m) => el('span', { class: 'mj-marca-tag', text: m }))),
    ]),
    !(spec.decisoes || []).some((d) => d.papel !== 'oculto') ? null : el('div', { class: 'mj-decide' }, [
      el('span', { class: 'mj-decide-t', text: 'O Jev decide aqui' }),
      el('div', { class: 'mj-decide-lista' }, (spec.decisoes || []).filter((d) => d.papel !== 'oculto').slice(0, 6).map((d) => {
        const det = d.tipo === 'choice' ? `${listaOpcoes(d, ctxBase).length} options` : d.tipo === 'score' ? `${listaNiveis(d).length} levels` : 'yes or no';
        return el('button', { class: 'mj-dec', type: 'button', title: 'See the question and the criteria', onclick: () => abrirDecisao(d) }, [
          el('i', { class: 't-' + d.tipo, text: MARCA_TIPO[d.tipo] }), el('b', { text: d.titulo || d.rotulo || d.id }), el('span', { text: det }),
        ]);
      }).concat((spec.decisoes || []).filter((d) => d.papel !== 'oculto').length > 6 ? [el('button', { class: 'mj-dec', type: 'button', title: 'See all decisions', onclick: () => abrirAdapte() }, [el('b', { text: `+${(spec.decisoes || []).filter((d) => d.papel !== 'oculto').length - 6}` }), el('span', { text: 'more' })])] : [])),
    ]),
  ]);

  const area = el('main', { class: 'mj-area mj-motor-' + spec.motor });
  const rodape = el('footer', { class: 'mj-rodape' }, [
    el('span', { html: 'Built with <b>Jev</b> (TypeSafe) via OpenRouter: Jev only <b>decides</b> — it chooses, scores and estimates. Every text on screen is ours.' }),
    el('span', { html: `Editable model: <code>app.config.mjs</code> · ${esc(spec.id)}` }),
  ]);
  document.body.append(topo, faixa, area, rodape);
  // minimal-font browsers (e.g. 18 px): the top bar swaps the button labels for icons so the title fits
  const sonda = el('span', { style: { position: 'absolute', visibility: 'hidden', fontSize: '10px' }, text: 'x' });
  document.body.append(sonda);
  if (parseFloat(getComputedStyle(sonda).fontSize) > 12) document.documentElement.classList.add('mj-fonte-grande');
  sonda.remove();

  // ---------- API ----------
  // silent: the failure comes back only as an exception, with no on-screen warning (periodic calls, like a game's).
  // The same warning does not repeat within 8 s (apps that call at every speech pause).
  let ultimoAviso = { msg: '', t: 0 };
  function avisar(msg, silencioso) {
    if (silencioso || (msg === ultimoAviso.msg && Date.now() - ultimoAviso.t < 8000)) return;
    ultimoAviso = { msg, t: Date.now() };
    toast(msg, 'erro');
  }
  async function decidir(entrada, rotulo, { silencioso = false } = {}) {
    let r, dados;
    try {
      r = await fetch('api/decidir', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(entrada) });
      dados = await r.json().catch(() => ({}));
    } catch (e) {
      avisar('No connection to the server. Try again.', silencioso);
      throw e;
    }
    if (!r.ok || dados.ok === false) {
      const msg = dados.error || dados.erro || `Erro ${r.status}`;
      avisar(msg, silencioso);
      const err = new Error(msg); err.status = r.status; err.codigo = dados.code; throw err;
    }
    registrar(dados._jev, rotulo);
    return dados;
  }

  function registrar(dbg, rotulo) {
    if (!dbg) return;
    metricas.chamadas++;
    metricas.decisoes += dbg.n_questions || 0;
    // ALR is local: the server reports cost 0. The teacher's spend (if any) comes separately.
    metricas.custo += dbg.cost || 0;
    metricas.custoProfessor += dbg.custo_professor || 0;
    if (dbg.provider) metricas.motor = dbg.provider;
    if (!dbg.cached && dbg.latency_ms != null) { metricas.ultima = dbg.latency_ms; metricas.latencias.push(dbg.latency_ms); }
    chamadas.push({ ...dbg, n: metricas.chamadas, hora: new Date().toLocaleTimeString('pt-BR'), rotulo });
    if (chamadas.length > 40) chamadas.shift();
    elLat.textContent = fmt.ms(metricas.ultima);
    elLat.parentElement.className = 'mj-metrica ' + (metricas.ultima == null ? '' : metricas.ultima < 500 ? 'bom' : metricas.ultima < 1000 ? 'medio' : 'ruim');
    elDec.textContent = fmt.int(metricas.decisoes);
    const ehAlr = /^ALR/i.test(metricas.motor || '');
    elCusto.textContent = ehAlr ? 'free' : fmt.usd(metricas.custo);
    const mc = document.getElementById('mj-metrica-custo');
    if (mc) mc.title = ehAlr
      ? 'ALR engine (local): no cloud cost' + (metricas.custoProfessor > 0 ? ' · teacher consulted: ' + fmt.usd(metricas.custoProfessor) : '')
      : 'Accrued cost of this page on OpenRouter';
    elLat.parentElement.classList.remove('pisca'); void elLat.offsetWidth; elLat.parentElement.classList.add('pisca');
    if (gaveta && gaveta.classList.contains('aberta')) abrirInspetor();
  }

  function abrirInspetor() {
    if (!gaveta) {
      gaveta = el('aside', { class: 'mj-gaveta', role: 'dialog', 'aria-label': 'What Jev received and answered' });
      document.body.append(gaveta, el('div', { class: 'mj-gaveta-fundo', onclick: () => gaveta.classList.remove('aberta') }));
      document.addEventListener('keydown', (e) => { if (e.key === 'Escape') gaveta.classList.remove('aberta'); });
    }
    gaveta.innerHTML = '';
    gaveta.append(el('header', {}, [
      el('span', { class: 'mj-logo', html: BOLT + 'JEV' }), el('h3', { text: 'What Jev received and answered' }),
      el('button', { class: 'mj-btn mj-btn--sm', type: 'button', 'aria-label': 'Close', onclick: () => gaveta.classList.remove('aberta') }, ['✕']),
    ]));
    const corpo = el('div', { class: 'corpo' }, [el('p', { class: 'mj-explica', html: 'Jev does not write text. It receives a <b>state</b> (the data) and <b>typed questions</b> — <code>choice</code>, <code>score</code> and <code>noul</code> — and returns <b>probabilities</b> in a single pass. These are the real calls of this page.' })]);
    if (!chamadas.length) corpo.append(el('p', { class: 'mj-vazio', text: 'No calls yet. Press ▶ See it working and come back here.' }));
    for (const c of chamadas.slice().reverse().slice(0, 15)) {
      const pre = el('pre', { class: 'mj-json' });
      const abas = el('div', { class: 'mj-abas' });
      const vistas = { Questions: c.request && c.request.questions, Answers: c.response && c.response.answers, State: c.request && c.request.state };
      let primeira = true;
      for (const [nome, dado] of Object.entries(vistas)) {
        const b = el('button', { type: 'button', class: primeira ? 'on' : '', text: nome });
        b.onclick = () => { abas.querySelectorAll('button').forEach((x) => x.classList.remove('on')); b.classList.add('on'); pre.innerHTML = jsonCor(dado); };
        abas.append(b);
        if (primeira) { pre.innerHTML = jsonCor(dado); primeira = false; }
      }
      corpo.append(el('div', { class: 'mj-chamada' }, [
        el('div', { class: 'hd', html: `<span>#${c.n}</span><span><b>${c.n_questions}</b> question(s)</span><span>latency <b>${fmt.ms(c.latency_ms)}</b></span><span>cost <b>${fmt.usd(c.cost)}</b></span>${c.cached ? '<span class="mj-chip">cache</span>' : ''}<span class="dim">${c.hora}</span>${c.rotulo ? `<span class="mj-chip acento">${esc(c.rotulo)}</span>` : ''}` }),
        abas, pre,
      ]));
    }
    gaveta.append(corpo);
    gaveta.classList.add('aberta');
  }

  function abrirDecisao(d) {
    const box = el('div', { class: 'mj-dec-detalhe' });
    box.append(el('p', { html: `<span class="mj-chip">${d.tipo}</span> <b>${esc(NOME_TIPO[d.tipo])}</b>` }));
    box.append(el('p', { class: 'mj-pergunta', text: d.pergunta }));
    if (d.tipo === 'choice') box.append(el('ul', {}, listaOpcoes(d, ctxBase).map((o) => el('li', { html: `<b>${esc(o.icone ? o.icone + ' ' : '')}${esc(o.rotulo)}</b> — ${esc(o.desc || '')}` }))));
    if (d.tipo === 'score') box.append(el('ol', { start: '0' }, listaNiveis(d).map((n) => el('li', { html: `<b>${esc(n.rotulo)}</b>${n.desc && n.desc !== n.rotulo ? ' — ' + esc(n.desc) : ''}` }))));
    if (d.tipo === 'noul') box.append(el('p', { class: 'dim', text: 'Jev returns the probability of "yes". 0.5 means "I do not know".' + (d.limiar ? ` Here, from ${fmt.pct(d.limiar)} on the app counts it as "yes".` : '') }));
    box.append(el('p', { class: 'dim', html: 'To change the rule, edit this decision in <code>app.config.mjs</code>: the question text and the criteria <b>are</b> the policy.' }));
    modal(d.titulo || d.id, box);
  }

  function abrirComo() {
    const decs = (spec.decisoes || []).filter((d) => d.papel !== 'oculto');
    const box = el('div', { class: 'mj-como' }, [
      el('p', { text: spec.descricao || spec.resumo || '' }),
      el('div', { class: 'mj-marcas' }, (spec.marcas || []).map((m) => el('span', { class: 'mj-marca-tag', text: m }))),
      decs.length ? el('p', { class: 'dim', style: { margin: '14px 0 0' }, text: 'Jev decides here (click to see the question and the options):' }) : null,
      el('div', { class: 'mj-decide-lista' }, decs.map((d) => {
        const det = d.tipo === 'choice' ? `${listaOpcoes(d, ctxBase).length} options` : d.tipo === 'score' ? `${listaNiveis(d).length} levels` : 'yes or no';
        return el('button', { class: 'mj-dec', type: 'button', onclick: () => abrirDecisao(d) }, [el('i', { class: 't-' + d.tipo, text: MARCA_TIPO[d.tipo] }), el('b', { text: d.titulo || d.rotulo || d.id }), el('span', { text: det })]);
      })),
      spec.palco && spec.palco.comoTestar ? el('p', { style: { margin: '14px 0 0' }, html: '<b>How to test it live:</b> ' + esc(spec.palco.comoTestar) }) : null,
    ]);
    modal(spec.titulo, box, { largo: true });
  }

  function abrirAdapte() {
    const decs = (spec.decisoes || []).map((d) => {
      const base = { id: d.id, tipo: d.tipo, pergunta: d.pergunta };
      if (d.tipo === 'choice') base.opcoes = Object.fromEntries(listaOpcoes(d, ctxBase).slice(0, 4).map((o) => [o.id, o.desc || o.rotulo]));
      if (d.tipo === 'score') base.niveis = listaNiveis(d).map((n) => n.rotulo);
      return base;
    });
    const box = el('div', { class: 'mj-adapte' }, [
      el('p', { html: `This whole app is defined in a single file, <code>app.config.mjs</code>. To use it in your business:` }),
      el('ol', {}, [
        el('li', { html: window.MJ_KIT ? `In the kit folder, open <code>apps/modelos/public/${spec.id}/app.config.mjs</code>.` : hosted ? 'Click <b>⬇ Download</b> and unzip the folder.' : 'Open this app folder.' }),
        el('li', { html: 'Replace the <b>context</b> (your business rules and data), the <b>decisions</b> (the questions Jev answers) and the example <b>data</b>.' }),
        el('li', { html: window.MJ_KIT ? 'Ask your agent in the kit folder: "adapte o app ' + spec.id + ' to my clinic / store / office and publish it".' : 'Create a key at <b>openrouter.ai</b>, put it in the <code>.env</code> file and run <code>node server.mjs</code> (Node 22, nothing to install).' }),
        el('li', { html: window.MJ_KIT ? 'To use it in another project: <code>node kit/jev-kit.mjs exportar ' + spec.id + '</code>.' : 'Ask any AI for help: "adapt this app.config.mjs to my clinic / store / office".' }),
      ]),
      el('p', { class: 'dim', text: 'The decisions of this app, as they are in the file (summary):' }),
      el('pre', { class: 'mj-json', html: jsonCor(decs) }),
    ]);
    modal('Adapt it to your case', box, { largo: true });
  }

  // ---------- motor ----------
  let motor;
  try {
    const mod = await import(`./${spec.motor}.js`);
    motor = await mod.criar({ spec, area, decidir, contexto: ctxBase, registrar });
  } catch (e) {
    console.error(e);
    area.append(el('p', { class: 'mj-erro', text: 'I could not build this app: ' + e.message }));
    return;
  }

  // ---------- automatic playback (for the video) ----------
  let ctl = null;
  async function tocar() {
    if (ctl) { ctl.abort(); return; }
    ctl = new AbortController();
    btPlay.classList.add('tocando'); btPlay.querySelector('.ic').textContent = '■'; btPlay.querySelector('.tx').textContent = 'Stop';
    try {
      await motor.tocar(ctl.signal);
    } catch (e) {
      if (e.name !== 'AbortError') { console.error(e); if (!e.status) toast('The demonstration stopped: ' + e.message, 'erro'); }
    } finally {
      ctl = null;
      btPlay.classList.remove('tocando'); btPlay.querySelector('.ic').textContent = '▶'; btPlay.querySelector('.tx').textContent = 'Ver de novo';
    }
  }
  btPlay.addEventListener('click', tocar);
  if (params.has('auto')) { await sleep(500); tocar(); }
  window.MJ = { spec, metricas, chamadas, tocar, motor };
}

function aplicarTema(spec) {
  const t = spec.tema || {};
  const raiz = document.documentElement;
  if (t.acento) raiz.style.setProperty('--mj-acento', t.acento);
  if (t.acento2) raiz.style.setProperty('--mj-acento2', t.acento2);
  if (t.modo === 'claro') raiz.classList.add('mj-claro');
  if (t.fonte === 'serif') raiz.classList.add('mj-serif');
  if (t.fonte === 'mono') raiz.classList.add('mj-mono');
}
