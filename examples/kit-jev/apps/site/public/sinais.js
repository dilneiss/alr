// sinais.js — the tracker. Turns what the person does (open, read, search, scroll, stop, leave) into the `sinais` object
// that goes to POST /api/decide. The format matches limpar() in server.mjs field by field.
import { S, $, now, r1, on, emit, SEC, FORM, nomeSecao, item, auto, topoUtil, fracaoVisivel } from './core.js';

const LEU_MS = 4000;        // item open and on screen for 4 s = "read"
const PASSOU_MS = 1200;     // mouse resting on a closed item for 1.2 s = "hovered"
const PRECO_VEZ_MS = 400;   // mouse pass on the price that counts as "looked"
const PRECO_FORTE_MS = 1500; // end of a long pass on the price calls Jev
const OCIOSO_MS = 12000;

const nomeIt = (secao, id) => { const x = item(secao, id); return x ? x.nome : String(id); };
const curto = (t) => (t.length <= 60 ? t : t.slice(0, 59) + '…');

// ------------------------------------------------------------------ event log
export function evento(txt, forte) {
  txt = curto(txt);
  S.eventos.push({ t: now(), txt });
  if (S.eventos.length > 40) S.eventos.shift();
  emit('evento', { txt, forte: !!forte });
  if (forte) emit('pedir', { motivo: txt, urgente: forte === 'urgente' });
}
// what the person did, in plain language, for labels like "because you opened X and Y"
export function feito(txt) {
  const ult = S.feitos[S.feitos.length - 1];
  if (ult && ult.txt === txt) return;
  S.feitos.push({ t: now(), txt });
  if (S.feitos.length > 20) S.feitos.shift();
}
export function porque(n = 2) {
  const f = S.feitos.slice(-n).map((x) => x.txt);
  if (!f.length) return '';
  const verbo = (t) => t.split(' ')[0];
  const partes = f.map((t, i) => (i > 0 && verbo(t) === verbo(f[i - 1]) ? t.slice(verbo(t).length + 1) : t));
  return 'because you ' + (partes.length === 1 ? partes[0] : partes.slice(0, -1).join(', ') + ' and ' + partes[partes.length - 1]);
}

function itemReg(secao, id) {
  let e = S.itens.find((x) => x.secao === secao && x.id === id);
  if (!e) { e = { secao, id, acao: 'passou', ms: 0, aberto: false, abriu: false, lido: false }; S.itens.push(e); }
  else { S.itens.splice(S.itens.indexOf(e), 1); S.itens.push(e); }
  if (S.itens.length > 40) S.itens.shift();
  return e;
}

// ------------------------------------------------------------------ page events
on('secao', ({ id, aberta, origem }) => {
  const st = S.sec[id];
  if (aberta) {
    if (!st.vezes) st.ordem = ++S.ordemAb;
    st.vezes++; st.aberta = true; st.abertaEm = now(); st.fechouRapido = false;
    evento(`opened ${nomeSecao(id)}${origem === 'jev' ? ' (Jev suggestion)' : ''}`, true);
    feito(`opened ${nomeSecao(id)}`);
  } else {
    st.aberta = false;
    if (now() - st.abertaEm < 3500) st.fechouRapido = true;
    for (const e of S.itens) if (e.secao === id) e.aberto = false;
    evento(`closed ${nomeSecao(id)}${st.fechouRapido ? ' soon after opening' : ''}`, true);
  }
});

on('item', ({ secao, id, aberto, viaBusca }) => {
  const e = itemReg(secao, id);
  const nome = nomeIt(secao, id);
  if (aberto) {
    e.aberto = true;
    if (!e.abriu) { e.abriu = true; e.acao = viaBusca ? 'buscou' : 'abriu'; }
    const tipo = SEC(secao).tipo;
    const verbo = tipo === 'depoimentos' ? `opened the testimonial from ${nome}` : tipo === 'trilhas' ? `opened the ${nome} trail` : `opened ${nome}`;
    evento(verbo + (viaBusca ? ' (via search)' : ''), true);
    feito(tipo === 'depoimentos' ? `read ${nome}` : `opened ${nome}`);
  } else {
    e.aberto = false;
    evento(`closed ${nome}`);
  }
});

on('bloco', ({ aberto, titulo }) => {
  if (!aberto) return;
  const t = titulo.slice(0, 60);
  S.blocos = S.blocos.filter((b) => b !== t);
  S.blocos.push(t);
  if (S.blocos.length > 6) S.blocos.shift();
  evento(`opened ${t}`, true);
  feito(`opened ${t.split(' · ').slice(0, 2).join(' · ')}`);
});

on('faq', ({ id, aberto, pergunta }) => {
  if (!aberto) return;
  if (!S.faq.includes(id)) S.faq.push(id);
  evento(`opened “${pergunta}”`, true);
  feito(`opened “${pergunta}”`);
});

let ultBusca = { t: -1e9, q: '' };
on('busca', ({ secao, q }) => {
  const n = String(q || '').trim().slice(0, 40);
  if (n.length < 2) return;
  // typing slowly: "ro" → "rot" → "route" becomes one search
  const ult = S.buscas[S.buscas.length - 1];
  if (ult && now() - ultBusca.t < 5000 && (n.startsWith(ult) || ult.startsWith(n))) S.buscas[S.buscas.length - 1] = n;
  else S.buscas.push(n);
  if (S.buscas.length > 4) S.buscas.shift();
  ultBusca = { t: now(), q: n };
  evento(`searched “${n}” in ${nomeSecao(secao)}`, true);
  const fl = S.feitos[S.feitos.length - 1];
  if (fl && /^searched “/.test(fl.txt) && now() - fl.t < 5000) S.feitos.pop();
  feito(`searched “${n}”`);
});

on('cta', ({ tipo, n }) => {
  const c = S.cta;
  const f = FORM(), conv = S.D.conversao;
  if (tipo === 'clique') { c.cliques++; evento(`clicked “${conv.cta}”`, 'urgente'); }
  else if (tipo === 'abriu') { c.checkout_aberto = true; evento(`opened the ${f} (demo)`, true); }
  else if (tipo === 'campos') { evento(`filled ${n} field(s) in ${f}`); }
  else if (tipo === 'erro') { c.erros++; evento(`error finishing ${f}`, true); }
  else if (tipo === 'entrou') { c.entrou = true; evento(`${conv.concluida} (demo)`, 'urgente'); }
  else if (tipo === 'fechou') { c.checkout_aberto = false; evento(`closed ${f}`, true); }
});

// ------------------------------------------------------------------ scroll, mouse, clicks, copy, exit
const R = { lastY: window.scrollY, dir: 0, runStart: window.scrollY, hist: [] };
window.addEventListener('scroll', () => {
  if (!S.D) return;
  const y = window.scrollY, t = now();
  const docH = Math.max(1, document.documentElement.scrollHeight - window.innerHeight);
  const ro = S.rolagem;
  ro.atual = Math.round(Math.min(1, y / docH) * 100);
  ro.max = Math.max(ro.max, ro.atual);
  if (t < auto.ate) { R.lastY = y; R.runStart = y; R.hist.length = 0; return; }
  const dy = y - R.lastY;
  if (Math.abs(dy) >= 1) {
    const d = dy > 0 ? 1 : -1;
    if (d !== R.dir) { if (R.dir !== 0 && Math.abs(R.lastY - R.runStart) > 60) ro.inversoes.push(t); R.runStart = R.lastY; R.dir = d; }
  }
  const antes = R.lastY;
  R.lastY = y;
  R.hist.push([t, y, antes]);
  while (R.hist.length && t - R.hist[0][0] > 1500) R.hist.shift();
  const first = R.hist[0];
  if (first && first[2] - y > 1100 && y < 450 && t - ro.subiuEm > 3000) { ro.subiuEm = t; evento('scrolled quickly back to the top', true); }
  const ref = R.hist.find((h) => t - h[0] <= 500);
  if (ref && y - ref[2] > Math.max(1100, window.innerHeight * 1.25) && t - ro.desceuEm > 2500) { ro.desceuEm = t; ro.rapidas.push(t); evento('scrolled too fast downward', true); }
  atividade();
}, { passive: true });

function atividade() { if (!S.D) return; if (S.ocioso) { S.ocioso = false; } S.ultimaAtividade = now(); }
['mousemove', 'keydown', 'wheel', 'touchstart', 'pointerdown'].forEach((t) => document.addEventListener(t, atividade, { passive: true, capture: true }));

const FORA = '.jev-topbar, .trilho, .palco, .doca, .dlg, .raiox, .raiox-fundo, .folha, .sim-menu, .sim-hud, .sim-resumo, .jev-drawer, .jev-drawer-backdrop, .jev-toasts, .jev-dg';
const cliquesRec = [];
let raivaEm = -1e9;
document.addEventListener('click', (e) => {
  const tg = e.target;
  if (!S.D || !tg || !tg.closest || tg.closest(FORA)) return;
  if (e.detail === 0) return; // keyboard
  const t = now(), x = e.clientX, y = e.clientY;
  cliquesRec.push({ t, x, y });
  while (cliquesRec.length && t - cliquesRec[0].t > 1000) cliquesRec.shift();
  if (cliquesRec.filter((c) => Math.hypot(c.x - x, c.y - y) < 60).length >= 3 && t - raivaEm > 1200) { raivaEm = t; S.cliques.raiva++; evento('rage clicks (3 in less than 1 s)', true); }
  if (!tg.closest('a[href], button, input, select, textarea, label, summary, [role="button"], [role="tab"]')) { S.cliques.mortos++; evento('clicked on something unresponsive'); }
}, true);

document.addEventListener('copy', () => {
  if (!S.D) return;
  const s = String(window.getSelection() || '').replace(/\s+/g, ' ').trim().slice(0, 40);
  if (!s) return;
  if (/R\$/.test(s)) { S.preco.copiou = true; evento(`copied “${s}”`, true); }
  else evento(`copied “${s}”`);
});

document.addEventListener('mouseout', (e) => {
  if (!S.D || e.relatedTarget || e.clientY > 0) return;
  if (window.jevUx) (window.jevUx.saidas || (window.jevUx.saidas = [])).push({ real: e.isTrusted, x: Math.round(e.clientX), y: Math.round(e.clientY), alvo: e.target && (e.target.id || String(e.target.className).slice(0, 30) || e.target.tagName), sim: S.simulando, t: Math.round((now() - S.t0) / 1000) });
  const t = now();
  if (S.saida.em != null && t - S.saida.em < 1500) return;
  S.saida.vezes++; S.saida.em = t;
  evento('mouse left through the top of the window', 'urgente');
});

// ------------------------------------------------------------------ mouse hover: price and closed items
const H = { preco: null, precoEm: 0, item: null, itemEm: 0, itemMarcado: false };
document.addEventListener('mouseover', (e) => {
  const t = e.target;
  if (!t || !t.closest) return;
  const p = t.closest('[data-preco]');
  if (p !== H.preco) { fimPreco(); if (p) { H.preco = p; H.precoEm = now(); } }
  const it = t.closest('article[data-item]');
  if (it !== H.item) { H.item = it; H.itemEm = now(); H.itemMarcado = false; }
}, true);
document.addEventListener('mouseout', (e) => {
  if (!e.relatedTarget) { fimPreco(); H.item = null; }
}, true);
function fimPreco() {
  if (!H.preco || !S.D) return;
  const dur = now() - H.precoEm;
  H.preco = null;
  if (dur >= PRECO_VEZ_MS) S.preco.vezes++;
  if (dur >= PRECO_FORTE_MS) evento(`hovered over the price (${Math.round(dur / 1000)} s)`, true);
}

// ------------------------------------------------------------------ 250 ms tick: where the person is, how much they read, whether they stopped
let ultTique = now();
function linhaLeitura() { const top = topoUtil(); return top + (window.innerHeight - top) * 0.36; }
function secaoNaTela() {
  const y = linhaLeitura();
  let achou = null, ultimaAcima = null;
  for (const sec of document.querySelectorAll('#portas > .porta')) {
    const r = sec.getBoundingClientRect();
    if (r.top <= y && r.bottom >= y) { achou = sec; break; }
    if (r.bottom < y) ultimaAcima = sec;
  }
  if (achou) return achou.dataset.sec;
  const portas = $('#portas').getBoundingClientRect();
  if (portas.top > y) return 'topo';
  return ultimaAcima ? ultimaAcima.dataset.sec : 'topo';
}

setInterval(() => {
  const t = now(), dt = Math.min(1000, t - ultTique);
  ultTique = t;
  if (document.hidden || !S.D) return;
  const sec = secaoNaTela();
  if (sec !== S.secaoAtual) { S.secaoAtual = sec; if (sec !== 'topo') evento(`looking at ${nomeSecao(sec)}`); }
  // focused list: an OPEN list whose content area crosses the window (60 px margin)
  let lista = '';
  if (S.LISTAS.includes(sec) && S.sec[sec].aberta) {
    const c = document.getElementById('c-' + sec);
    if (c && !c.hidden) { const r = c.getBoundingClientRect(); if (r.top < window.innerHeight - 60 && r.bottom > topoUtil() + 60) lista = sec; }
  }
  S.listaEmFoco = lista;
  // time with the section open and on screen
  for (const id of S.SECOES) {
    const st = S.sec[id];
    if (st.aberta && fracaoVisivel(document.getElementById('s-' + id)) > 0.05) st.abertaMs += dt;
  }
  // reading time for each open item
  for (const e of S.itens) {
    if (!e.aberto) continue;
    const art = document.getElementById(`i-${e.secao}-${e.id}`);
    if (!art || fracaoVisivel(art) < 0.2) continue;
    e.ms += dt;
    if (!e.lido && e.ms >= LEU_MS) { e.lido = true; e.acao = 'leu'; evento(`read ${nomeIt(e.secao, e.id)} (${Math.round(e.ms / 1000)} s)`); feito(`read ${nomeIt(e.secao, e.id)}`); }
  }
  // price: total time with the mouse over it
  if (H.preco) S.preco.hoverMs += dt;
  // closed item with the mouse resting on it = "hovered"
  if (H.item && !H.itemMarcado && t - H.itemEm >= PASSOU_MS) {
    H.itemMarcado = true;
    const { secao, item: id } = H.item.dataset;
    if (secao && id && !S.itens.some((x) => x.secao === secao && x.id === id)) { itemReg(secao, id); evento(`hovered over ${nomeIt(secao, id)}`); }
  }
  // idle
  if (!S.ocioso && t - S.ultimaAtividade >= OCIOSO_MS) { S.ocioso = true; evento('idle for 12 s', true); }
  emit('tique', { dt });
}, 250);

// ------------------------------------------------------------------ the summary sent to Jev (limpar() contract in server.mjs)
const seg = (ms) => r1(ms / 1000);
export function sinais() {
  const t = now(), ro = S.rolagem;
  const itens = S.itens.filter((e) => S.LISTAS.includes(e.secao)).slice(-14).map((e) => ({ secao: e.secao, id: String(e.id), acao: e.acao, s: seg(e.ms) }));
  return {
    t: Math.round((t - S.t0) / 1000),
    secao_atual: S.secaoAtual,
    lista_em_foco: S.listaEmFoco,
    rolagem: {
      max: ro.max, atual: ro.atual,
      inversoes_20s: ro.inversoes.filter((x) => t - x < 20000).length,
      rapidas_20s: ro.rapidas.filter((x) => t - x < 20000).length,
      desceu_rapido: t - ro.desceuEm < 5000,
      subiu_rapido: t - ro.subiuEm < 6000,
    },
    abertas: S.SECOES.filter((id) => S.sec[id].vezes > 0).map((id) => {
      const st = S.sec[id];
      return { id, ordem: st.ordem, vezes: st.vezes, aberta_s: seg(st.abertaMs), aberta_agora: st.aberta, fechou_rapido: st.fechouRapido };
    }),
    itens,
    subitens: { blocos: S.blocos.slice(-6) },
    buscas: S.buscas.slice(-4),
    faq: S.faq.slice(),
    preco: { hover_s: seg(S.preco.hoverMs), vezes: S.preco.vezes, copiou: S.preco.copiou },
    cta: { cliques: S.cta.cliques, checkout_aberto: S.cta.checkout_aberto, campos: S.cta.campos, erros: S.cta.erros, entrou: S.cta.entrou },
    cliques: { raiva: S.cliques.raiva, mortos: S.cliques.mortos },
    ocioso_s: Math.round((t - S.ultimaAtividade) / 1000),
    saida: { vezes: S.saida.vezes, ha_s: S.saida.em == null ? null : Math.round((t - S.saida.em) / 1000) },
    guia: {
      acoes: S.guia.acoes.slice(-8),
      desde_s: S.guia.ultimaEm == null ? null : Math.round((t - S.guia.ultimaEm) / 1000),
      sugeriu: S.guia.sugeriu, aceitou: S.guia.aceitou, ignorou: S.guia.ignorou,
    },
    eventos: S.eventos.slice(-10).map((e) => e.txt),
  };
}

// only meaningful changes trigger a new decision (time passing alone does not spend a call)
export function chave(s) {
  return JSON.stringify([
    s.secao_atual, s.lista_em_foco, Math.floor(s.rolagem.max / 10), s.rolagem.inversoes_20s, s.rolagem.rapidas_20s, s.rolagem.desceu_rapido, s.rolagem.subiu_rapido,
    s.abertas.map((a) => [a.id, a.vezes, Math.min(9, Math.floor(a.aberta_s / 10)), a.aberta_agora, a.fechou_rapido]),
    s.itens.map((i) => [i.secao, i.id, i.acao, Math.min(6, Math.floor(i.s / 5))]),
    s.subitens.blocos, s.buscas, s.faq, [s.preco.vezes, Math.min(5, Math.floor(s.preco.hover_s / 3)), s.preco.copiou], s.cta, s.cliques,
    s.ocioso_s >= 12 ? (s.ocioso_s >= 40 ? 2 : 1) : 0, s.saida.vezes, s.guia.acoes, s.guia.aceitou, s.guia.ignorou,
  ]);
}
