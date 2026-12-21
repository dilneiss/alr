// Intent-Reading Site — the sales page described in public/dados/site.json, where ALMOST EVERYTHING starts closed.
// The visitor chooses what to open, and each opening (which section, which item, how long they stayed, what they searched, which question
// they opened) is a strong signal of what they want. On every important event, the browser summarizes behavior and Jev answers
// 7 to 9 questions in a single call: who the visitor is, what they want, the next CLOSED section worth opening, which
// item to highlight in the list they are viewing, the current objection, where to start, which testimonial resembles them, and what
// the page should do now. The "next" and "highlight" options are built on every call from what is still
// closed and what is on screen. All content and policy (profiles, interests, objections) come from site.json.
import fs from 'node:fs';
import { createApp, HttpError } from '../../shared/server/kit.mjs';

const SITE = JSON.parse(fs.readFileSync(new URL('./public/dados/site.json', import.meta.url), 'utf8'));
const SEC = SITE.secoes;
const POR_ID = Object.fromEntries(SEC.map((s) => [s.id, s]));
const DO_TIPO = (t) => SEC.filter((s) => s.tipo === t);
const UM = (t) => DO_TIPO(t)[0] || null;
const TRILHAS = UM('trilhas'), OFERTA = UM('oferta'), FAQ = UM('faq'), DEPO = UM('depoimentos');
const CONV = SITE.conversao, J = SITE.jev;

// {n:<id>} = how many items the section has; {total:<id>} = sum of n across tracks (the browser does the same)
const contar = (s) => (['trilhas', 'lista', 'depoimentos', 'faq'].includes(s.tipo) ? s.itens.length : s.tipo === 'espacos' ? s.cards.length : 0);
const preencher = (t) => String(t || '')
  .replace(/\{n:([a-z0-9_]+)\}/g, (m, id) => (POR_ID[id] ? String(contar(POR_ID[id])) : m))
  .replace(/\{total:([a-z0-9_]+)\}/g, (m, id) => (POR_ID[id] ? String(POR_ID[id].itens.reduce((a, x) => a + x.n, 0)) : m));

// ---------------------------------------------------------------------------------------------------------------
// What exists on the page
// ---------------------------------------------------------------------------------------------------------------
export const SECOES = Object.fromEntries(SEC.map((s) => [s.id, preencher(s.jev)]));   // what it contains + who it is most valuable for
export const SECAO_INFO = Object.fromEntries(SEC.map((s) => [s.id, [s.emoji, s.nome]]));
const IDS_SECAO = Object.keys(SECOES);

// sections that are item lists: Jev chooses what to highlight inside them (options built on every call)
const curto = (t, n) => { t = String(t || ''); return t.length <= n ? t : t.slice(0, t.lastIndexOf(' ', n)).replace(/[,;:—-]+$/, '') + '…'; };
const opcao = (s, x) => {
  if (s.tipo === 'trilhas') return `${x.nome} (${x.n} ${x.n === 1 ? s.unidade[0] : s.unidade[1]}): ${x.frase} ${curto(x.desc, 150)}`;
  if (s.tipo === 'depoimentos') return `${x.nome}${x.papel ? ', ' + x.papel : ''}: “${x.texto}”${s.exemplo ? ' (example)' : ''}`;
  const base = `${x.nome}${x.frase ? ' — ' + x.frase.replace(/[.!…]+$/, '') : ''}`;
  if (s.formato === 'icones') return `${x.nome} (${x.rotulo}): ${curto(x.desc, 150)}`;
  return s.itens.length <= 20 ? `${base}: ${curto(x.desc, 150)}` : x.grupo ? `${base} (${x.grupo})` : base;
};
const LISTAS = Object.fromEntries(SEC.filter((s) => ['trilhas', 'lista', 'depoimentos'].includes(s.tipo)).map((s) => [s.id, s.itens.map((x) => [String(x.id), opcao(s, x)])]));
const NOMES_ITEM = Object.fromEntries(SEC.filter((s) => LISTAS[s.id]).map((s) => [s.id, Object.fromEntries(s.itens.map((x) => [String(x.id), x.nome]))]));

// ---------------------------------------------------------------------------------------------------------------
// Questions to Jev — the criteria are the personalization policy (written in site.json, section 3.4)
// ---------------------------------------------------------------------------------------------------------------
const PERFIS = { ...Object.fromEntries(J.perfis.map((p) => [p.id, preencher(p.criterio)])), indefinido: 'Cannot tell yet: opened little or nothing, or opened unrelated things' };
const PERFIL_INFO = { ...Object.fromEntries(J.perfis.map((p) => [p.id, [p.emoji, p.rotulo]])), indefinido: ['🧭', 'Still exploring'] };
const INTERESSES = Object.fromEntries(J.interesses.map((x) => [x.id, preencher(x.criterio)]));
const INTERESSE_INFO = Object.fromEntries(J.interesses.map((x) => [x.id, [x.emoji, x.rotulo]]));
// each objection points to the REAL answer in the site.json FAQ
export const OBJECOES = {
  nenhuma: ['No apparent objection: explores or reads without doubt signals, or is already deciding', null],
  ...Object.fromEntries(J.objecoes.map((o) => [o.id, [preencher(o.criterio), o.faq]])),
};
const OBJECAO_INFO = { nenhuma: ['🙂', 'None'], ...Object.fromEntries(J.objecoes.map((o) => [o.id, [o.emoji, o.rotulo]])) };
const juntar = (xs) => (xs.length <= 1 ? xs.join('') : xs.slice(0, -1).join(', ') + ' and ' + xs[xs.length - 1]);
const nomesListas = juntar(SEC.filter((s) => ['trilhas', 'lista'].includes(s.tipo)).map((s) => s.nome));
const exObjecoes = J.objecoes.slice(0, 4).map((o) => o.rotulo.replace(/\?$/, '').toLowerCase()).join(', ');
const confianca = juntar([DEPO && DEPO.nome, UM('equipe') && UM('equipe').nome, OFERTA.garantia ? 'the guarantee' : 'the terms'].filter(Boolean));
export const ACOES = {
  nenhuma: 'Do nothing: the visitor is fine, reading what they opened, or the right help was just shown; do not interrupt',
  guiar: 'Guide to the next closed section worth opening: the visitor finished reading what they opened, stopped, scrolled without opening anything, or is lost',
  destacar_item: `Highlight, inside the open section, items that match this visitor: they are in a long list (${nomesListas}) going through several items`,
  responder_objecao: `Answer the current doubt with the official reply: there is a clear objection (e.g.: ${exObjecoes})`,
  montar_trilha: 'Build the visitor personal trail (where to start, what to try first, where to ask questions): they already opened 2 or more content sections with a clear profile',
  mostrar_prova: `Show a testimonial from someone similar to the visitor: they seem skeptical (opened ${confianca}) or are close to deciding`,
  convidar: `Invite to ${CONV.acao} with a tailored call to action: high interest, already saw what they wanted, returned to price or clicked “${CONV.cta}”`,
  segurar_saida: 'Hold the exit by showing what they opened and the real terms: the mouse left through the top of the window or scrolled back to the top quickly to leave',
};
if (!DEPO) delete ACOES.mostrar_prova; // without testimonials, the action does not exist
const ACAO_INFO = {
  nenhuma: ['🤫', 'Do not interrupt'], guiar: ['🧭', 'Guide to the next section'], destacar_item: ['✨', 'Highlight items for you'], responder_objecao: ['💡', 'Answer the doubt'],
  montar_trilha: ['🗺️', 'Build your trail'], mostrar_prova: ['💬', 'Show a similar testimonial'], convidar: ['🎟️', 'Tailored invitation'], segurar_saida: ['🚪', 'Hold the exit'],
};

function perguntas(s) {
  const fechadas = IDS_SECAO.filter((id) => !s.abertas.some((a) => a.id === id));
  const q = {
    perfil: { type: 'choice', instructions: 'From what the visitor opened, read, searched and asked on this page, who are they?', criteria: PERFIS },
    interesse: { type: 'choice', instructions: 'What does this visitor most want from this page NOW, based on what they opened and where they spent the most time?', criteria: INTERESSES },
    proxima: {
      type: 'choice', instructions: 'Of the sections the visitor HAS NOT OPENED yet, which one is most worth opening next, based on their profile and what they already opened? If nothing useful is left or they are already deciding, choose none.',
      criteria: { ...Object.fromEntries(fechadas.map((id) => [id, SECOES[id]])), nenhuma: 'None: they already opened what matters, or are already deciding' },
    },
    objecao: { type: 'choice', instructions: 'What doubt or objection is holding this visitor back NOW?', criteria: Object.fromEntries(Object.entries(OBJECOES).map(([k, [t]]) => [k, t])) },
    acao: {
      type: 'choice', instructions: 'What should the page do NOW to help this visitor? Do not repeat an action shown less than 25 s ago; if they are reading something they just opened, prefer not to interrupt.',
      criteria: ACOES,
    },
    trilha: { type: 'choice', instructions: TRILHAS.pergunta, criteria: Object.fromEntries(LISTAS[TRILHAS.id]) },
    // with only 1 testimonial there is nothing to choose (a choice needs 2 options): the question does not exist
    depoimento: DEPO && DEPO.itens.length >= 2 ? { type: 'choice', instructions: 'Which testimonial comes from someone most similar to this visitor?', criteria: Object.fromEntries(LISTAS[DEPO.id]) } : undefined,
    prob_entrar: { type: 'noul', instructions: `Will this visitor ${CONV.acao} on this visit?`, criteria: { true: `Will ${CONV.acao} on this visit`, false: `Will not ${CONV.acao} on this visit` } },
  };
  if (!q.depoimento) delete q.depoimento;
  // with all sections already open there is no "next" left to choose (a choice needs 2+ options): the question is omitted
  if (!fechadas.length) delete q.proxima;
  // highlight: only when it is inside an open list with 2 or more items (the options are the items in that list)
  if (s.lista_em_foco && LISTAS[s.lista_em_foco] && LISTAS[s.lista_em_foco].length >= 2) {
    const vistos = s.itens.filter((i) => i.secao === s.lista_em_foco).map((i) => NOMES_ITEM[s.lista_em_foco][i.id]).filter(Boolean);
    q.destaque = {
      type: 'choice',
      instructions: `The visitor is in the list "${SECAO_INFO[s.lista_em_foco][1]}". Which item should be shown first for THEM, based on their profile and what they opened on the page?${vistos.length ? ` They already looked at: ${vistos.slice(-5).join(', ')}.` : ''}`,
      criteria: Object.fromEntries(LISTAS[s.lista_em_foco]),
    };
  }
  return q;
}

// ---------------------------------------------------------------------------------------------------------------
// Validation of the summary sent by the browser (never trust the client) and state assembly
// ---------------------------------------------------------------------------------------------------------------
const num = (v, max) => { const n = Number(v); return Number.isFinite(n) ? Math.max(0, Math.min(max, Math.round(n * 10) / 10)) : 0; };
const oneOf = (v, list, dflt) => (list.includes(v) ? v : dflt);
const txt = (v, n) => String(v == null ? '' : v).replace(/[\u0000-\u001f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, n);
const obj = (v) => (v && typeof v === 'object' && !Array.isArray(v) ? v : {});
const arr = (v) => (Array.isArray(v) ? v : []);
const IDS_FAQ = FAQ.itens.map((f) => f.id);
const ACOES_ITEM = ['abriu', 'leu', 'buscou', 'passou'];

function limpar(raw) {
  const s = obj(raw), r = obj(s.rolagem), c = obj(s.cliques), sa = obj(s.saida), pr = obj(s.preco), ct = obj(s.cta), g = obj(s.guia);
  const abertas = arr(s.abertas).map((a) => obj(a)).filter((a) => IDS_SECAO.includes(a.id)).slice(0, IDS_SECAO.length).map((a) => ({
    id: a.id, ordem: num(a.ordem, 99), vezes: num(a.vezes, 99), aberta_s: num(a.aberta_s, 36000), aberta_agora: !!a.aberta_agora, fechou_rapido: !!a.fechou_rapido,
  }));
  const itens = arr(s.itens).map((i) => obj(i)).filter((i) => LISTAS[i.secao] && NOMES_ITEM[i.secao][String(i.id)]).slice(-14).map((i) => ({
    secao: i.secao, id: String(i.id), acao: oneOf(i.acao, ACOES_ITEM, 'abriu'), s: num(i.s, 3600),
  }));
  const sub = obj(s.subitens); // path → open blocks (short text)
  return {
    t: num(s.t, 36000),
    secao_atual: oneOf(s.secao_atual, [...IDS_SECAO, 'topo'], 'topo'),
    lista_em_foco: oneOf(s.lista_em_foco, Object.keys(LISTAS), ''),
    rolagem: { max: num(r.max, 100), atual: num(r.atual, 100), inversoes_20s: num(r.inversoes_20s, 99), rapidas_20s: num(r.rapidas_20s, 99), desceu_rapido: !!r.desceu_rapido, subiu_rapido: !!r.subiu_rapido },
    abertas,
    itens,
    blocos: arr(sub.blocos).map((b) => txt(b, 60)).filter(Boolean).slice(-6),
    buscas: arr(s.buscas).map((b) => txt(b, 40)).filter(Boolean).slice(-4),
    faq: [...new Set(arr(s.faq).filter((x) => IDS_FAQ.includes(x)))].slice(0, IDS_FAQ.length),
    preco: { hover_s: num(pr.hover_s, 3600), vezes: num(pr.vezes, 99), copiou: !!pr.copiou },
    cta: { cliques: num(ct.cliques, 99), checkout_aberto: !!ct.checkout_aberto, campos: num(ct.campos, 9), erros: num(ct.erros, 99), entrou: !!ct.entrou },
    cliques: { raiva: num(c.raiva, 99), mortos: num(c.mortos, 99) },
    ocioso_s: num(s.ocioso_s, 3600),
    saida: { vezes: num(sa.vezes, 99), ha_s: sa.ha_s == null ? null : num(sa.ha_s, 3600) },
    guia: {
      acoes: [...new Set(arr(g.acoes).filter((x) => x in ACOES && x !== 'nenhuma'))].slice(-8),
      desde_s: g.desde_s == null ? null : num(g.desde_s, 36000),
      sugeriu: oneOf(g.sugeriu, IDS_SECAO, ''), aceitou: num(g.aceitou, 99), ignorou: num(g.ignorou, 99),
    },
    eventos: arr(s.eventos).slice(-10).map((e) => txt(e, 60)).filter(Boolean),
  };
}

const FORM = CONV.tipo === 'pagamento' ? 'pagamento' : 'contato';
function montarEstado(s) {
  const nomeSec = (id) => SECAO_INFO[id][1];
  const abertas = [...s.abertas].sort((a, b) => a.ordem - b.ordem);
  const fechadas = IDS_SECAO.filter((id) => !s.abertas.some((a) => a.id === id));
  const itensTxt = s.itens.map((i) => `${nomeSec(i.secao)} → ${NOMES_ITEM[i.secao][i.id]} (${i.acao}${i.s ? `, ${i.s} s` : ''})`);
  return {
    pagina: `${preencher(J.pagina)} Almost everything starts CLOSED: the visitor clicks to open each section and each item.`,
    visitor_behavior: {
      time_on_page: `${s.t} s`,
      looking_at_now: s.secao_atual === 'topo' ? 'the top of the page' : nomeSec(s.secao_atual),
      sections_opened_in_order: abertas.length ? abertas.map((a) => `${nomeSec(a.id)} (${a.aberta_s} s open${a.vezes > 1 ? `, opened ${a.vezes}×` : ''}${a.fechou_rapido ? ', closed right after' : ''}${a.aberta_agora ? '' : ', already closed'})`) : 'none yet',
      sections_still_closed: fechadas.map(nomeSec),
      items_opened_or_read: itensTxt.length ? itensTxt : 'none',
      blocks_opened: s.blocos.length ? s.blocos : 'none',
      buscou: s.buscas.length ? s.buscas.map((b) => `"${b}"`) : 'nada',
      faq_opened: s.faq.length ? s.faq.map((id) => FAQ.itens.find((f) => f.id === id).pergunta) : 'none',
      price: OFERTA.preco ? (s.preco.vezes ? `hovered over the price ${s.preco.vezes} time(s), ${s.preco.hover_s} s in total${s.preco.copiou ? '; copied the value' : ''}` : 'has not looked closely at the price yet') : 'the page does not show a price (“Talk to us”)',
      final_action: s.cta.entrou ? `COMPLETED: ${CONV.concluida} (demo ${FORM} completed)` : s.cta.checkout_aberto ? `opened the ${FORM}: ${s.cta.campos} field(s) filled, ${s.cta.erros} error(s)` : s.cta.cliques ? `clicked “${CONV.cta}” ${s.cta.cliques} time(s)` : `did not click “${CONV.cta}”`,
      scrolling: `reached ${s.rolagem.max}% of the page (now at ${s.rolagem.atual}%); ${s.rolagem.inversoes_20s} reversals (up and down) in the last 20 s`
        + (s.rolagem.rapidas_20s ? `; scrolled too fast ${s.rolagem.rapidas_20s} time(s) in the last 20 s without opening anything` : '') + (s.rolagem.subiu_rapido ? '; just scrolled quickly back to the top' : ''),
      clicks: `${s.cliques.raiva} angry click burst(s); ${s.cliques.mortos} click(s) on unresponsive things`,
      parado_sem_mexer_ha: `${s.ocioso_s} s`,
      intencao_de_saida: s.saida.vezes ? `the mouse left through the top of the window ${s.saida.vezes} time(s), the last one ${s.saida.ha_s ?? 0} s ago` : 'none',
      recent_events: s.eventos.length ? s.eventos : 'none',
    },
    what_the_page_already_did: {
      actions_already_shown: s.guia.acoes.length ? s.guia.acoes : 'none',
      seconds_since_last_action: s.guia.desde_s == null ? 'no action yet' : s.guia.desde_s,
      last_suggested_section: s.guia.sugeriu ? `${nomeSec(s.guia.sugeriu)} (the visitor accepted ${s.guia.aceitou} suggestion(s) and ignored ${s.guia.ignorou})` : 'none',
    },
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Rotas
// ---------------------------------------------------------------------------------------------------------------
const app = createApp({ name: 'site', publicDir: new URL('./public/', import.meta.url) });
const stats = { decisoes: 0, acoes: {} };
const escolha = (a) => a && a.choice;
const prob = (a) => (a && a.probabilities && a.probabilities[a.choice]) || 0;
const ranking = (a, n = 5) => Object.entries((a && a.probabilities) || {}).sort((x, y) => y[1] - x[1]).slice(0, n).map(([id, p]) => ({ id, p }));

app.get('/api/config', () => ({
  ok: true, secoes: SECAO_INFO, perfis: PERFIL_INFO, interesses: INTERESSE_INFO,
  objecoes: Object.fromEntries(Object.entries(OBJECOES).map(([k, [, faq]]) => [k, { faq, rotulo: OBJECAO_INFO[k] }])),
  acoes: Object.fromEntries(Object.keys(ACOES).map((k) => [k, ACAO_INFO[k]])), listas: Object.keys(LISTAS),
}));

const sHas = (text, words) => { const t = pfoldSite(text); return words.some((w) => t.includes(w)); };
const pfoldSite = (value) => String(value == null ? '' : value).normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
function sChoice(a, key, choice, p = 0.86) {
  if (!a[key]) return;
  const old = a[key].probabilities || {};
  const keys = Object.keys(old).length ? Object.keys(old) : [choice];
  if (!keys.includes(choice)) keys.push(choice);
  const rest = Number(((1 - p) / Math.max(1, keys.length - 1)).toFixed(3));
  const probabilities = {};
  for (const k of keys) probabilities[k] = k === choice ? p : rest;
  a[key] = { type: 'choice', choice, confidence: p, probabilities };
}
function sNoul(a, key, value) {
  if (!a[key]) return;
  a[key] = { type: 'noul', noul: Math.max(0.01, Math.min(0.99, value)) };
}
function sitePolitica(s, q, a) {
  const opened = new Set(s.abertas.map((x) => x.id));
  const nOpened = opened.size;
  const has = (...ids) => ids.some((id) => opened.has(id));
  const text = [...s.buscas, ...s.eventos].join(' ');
  let perfil = 'indefinido';
  if (has('clube', 'caixa') && !has('cardapio')) perfil = 'rotina';
  else if (has('glossario', 'rotas') || (has('problema') && has('rotas'))) perfil = 'aprendiz';
  else if (has('cardapio', 'experiencias')) perfil = 'loja';
  else if (has('rotas') && has('glossario')) perfil = 'metodos';
  else if (nOpened >= 1) perfil = has('cardapio') ? 'loja' : has('clube', 'caixa') ? 'rotina' : 'iniciante';
  let interesse = 'provar';
  if (s.preco.vezes > 0 || s.preco.hover_s >= 8 || s.preco.copiou || s.cta.cliques > 0 || s.faq.length || has('clube', 'faq') || sHas(text, ['preco', 'caro', 'valor', 'plano', 'cancelar', 'price', 'cost', 'plan'])) interesse = 'condicoes';
  else if (has('glossario', 'rotas') || sHas(text, ['aprender', 'degust', 'taste', 'learn'])) interesse = 'aprender';
  else if (has('depoimentos')) interesse = 'prova';
  else if (has('cardapio', 'rotas', 'experiencias')) interesse = 'provar';
  else if (has('caixa', 'clube')) interesse = 'rotina';
  const obj = Object.keys(OBJECOES);
  let objecao = 'nenhuma';
  if (s.preco.vezes > 0 || s.preco.hover_s >= 6 || s.preco.copiou || sHas(text, ['preco', 'caro', 'valor', 'price', 'expensive'])) objecao = 'preco';
  else if (s.faq.some((id) => String(id).includes('cancel')) || sHas(text, ['cancelar', 'assinatura', 'fidelidade', 'cancel', 'locked in'])) objecao = 'cancelar';
  else if (sHas(text, ['frescor', 'fresco', 'validade', 'torra', 'fresh', 'roast'])) objecao = 'frescor';
  else if (has('clube') && !s.faq.length) objecao = 'nao_gostar';
  else if (has('problema', 'glossario') && !has('clube')) objecao = 'entender';
  const closed = IDS_SECAO.filter((id) => !opened.has(id));
  const preferencias = {
    aprender: ['glossario', 'rotas', 'depoimentos', 'clube', 'faq'], provar: ['rotas', 'clube', 'experiencias', 'depoimentos', 'caixa', 'faq'],
    rotina: ['caixa', 'clube', 'faq', 'rotas'], loja: ['rotas', 'experiencias', 'clube', 'caixa', 'faq'],
    condicoes: ['faq', 'clube', 'caixa', 'depoimentos'], prova: ['depoimentos', 'faq', 'clube', 'caixa'],
  };
  const ordem = [...(preferencias[interesse] || []), ...IDS_SECAO];
  const proxima = ordem.find((id) => closed.includes(id)) || (q.proxima ? 'nenhuma' : null);
  let acao = 'nenhuma';
  if (s.cta.cliques > 0 || s.cta.entrou) acao = 'convidar';
  else if (s.saida.vezes > 0 && (s.saida.ha_s == null || s.saida.ha_s <= 20)) acao = 'segurar_saida';
  else if (objecao !== 'nenhuma') acao = 'responder_objecao';
  else if (s.lista_em_foco && s.itens.filter((i) => i.secao === s.lista_em_foco).length >= 2) acao = 'destacar_item';
  else if (nOpened >= 2 && perfil !== 'indefinido') acao = 'montar_trilha';
  else if (nOpened === 0 || s.rolagem.inversoes_20s >= 3 || s.ocioso_s > 15 || (nOpened > 0 && !s.abertas.some((x) => x.aberta_agora))) acao = 'guiar';
  if (q.acao && !(acao in q.acao.criteria)) acao = 'guiar';
  sChoice(a, 'perfil', perfil, perfil === 'indefinido' ? 0.4 : 0.84);
  sChoice(a, 'interesse', interesse, 0.84);
  if (q.proxima && proxima) sChoice(a, 'proxima', proxima, 0.8);
  if (q.objecao) sChoice(a, 'objecao', objecao, objecao === 'nenhuma' ? 0.7 : 0.84);
  sChoice(a, 'acao', acao, 0.84);
  const trilhaKeys = Object.keys(LISTAS[TRILHAS.id] || {});
  const trilhaPrefer = interesse === 'rotina' ? ['cold', 'gelad', 'primeira', 'filtrad'] : perfil === 'metodos' || interesse === 'aprender' ? ['filtrad', 'primeira', 'cold', 'gelad'] : ['primeira', 'filtrad', 'cold', 'gelad'];
  const trilha = trilhaKeys.find((k) => trilhaPrefer.some((w) => pfoldSite(k).includes(w))) || trilhaKeys[0];
  if (trilha) sChoice(a, 'trilha', trilha, 0.82);
  if (q.destaque) {
    const id = s.lista_em_foco; const itensK = Object.keys(LISTAS[id] || {});
    const vistos = new Set(s.itens.filter((i) => i.secao === id).map((i) => String(i.id)));
    const pick = itensK.find((k) => !vistos.has(k)) || itensK[0];
    if (pick) sChoice(a, 'destaque', pick, 0.82);
  }
  if (q.depoimento) {
    const depK = Object.keys(LISTAS[DEPO.id] || {});
    if (depK.length) sChoice(a, 'depoimento', depK[0], 0.82);
  }
  const engajamento = s.cta.cliques > 0 ? 0.86 : (has('clube') && s.preco.vezes > 0) ? 0.7 : nOpened >= 2 ? 0.5 : 0.25;
  sNoul(a, 'prob_entrar', engajamento);
}

app.post('/api/decide', async ({ body, jev }) => {
  if (!body || !body.sinais || typeof body.sinais !== 'object') throw new HttpError(400, 'Behavior summary is missing.');
  const s = limpar(body.sinais);
  const q = perguntas(s);
  const r = await jev({ state: montarEstado(s), questions: q });
  const a = r.answers;
  sitePolitica(s, q, a);
  stats.decisoes++;
  const ac = escolha(a.acao);
  stats.acoes[ac] = (stats.acoes[ac] || 0) + 1;
  const ob = escolha(a.objecao);
  return {
    ok: true,
    perfil: { escolha: escolha(a.perfil), p: prob(a.perfil), probabilidades: a.perfil.probabilities },
    interesse: { escolha: escolha(a.interesse), p: prob(a.interesse), probabilidades: a.interesse.probabilities },
    proxima: { escolha: escolha(a.proxima), p: prob(a.proxima), ranking: ranking(a.proxima, 6) },
    destaque: a.destaque ? { secao: s.lista_em_foco, escolha: escolha(a.destaque), p: prob(a.destaque), ranking: ranking(a.destaque, 3) } : null,
    objecao: { escolha: ob, p: prob(a.objecao), faq: OBJECOES[ob] ? OBJECOES[ob][1] : null, probabilidades: a.objecao.probabilities },
    acao: { escolha: ac, p: prob(a.acao), probabilidades: a.acao.probabilities },
    trilha: { escolha: escolha(a.trilha), p: prob(a.trilha), ranking: ranking(a.trilha, 5) },
    depoimento: a.depoimento ? { escolha: escolha(a.depoimento), p: prob(a.depoimento) } : null,
    prob_entrar: a.prob_entrar ? a.prob_entrar.noul : 0,
    latency_ms: r.latency_ms, cost: r.cost, n_perguntas: Object.keys(q).length, cached: r.cached,
    _jev: r.debug,
  };
}, { rate: 120 });

app.get('/api/stats', () => ({ ok: true, ...stats }));

app.start(+(process.env.PORT || 4115));
