// Intentions on any site: generic route that the /_jev/intencoes.js script calls at the SAME site address.
// The browser sends only behavior counts (scroll, clicks, time, forms without values) and the page's own
// text (title, sections, main button). Jev reads the visitor state and chooses the reaction; the text is a script template.
// Usage in a showcase app: import { registrarIntencoes } from '../../shared/server/intencoes.mjs'; registrarIntencoes(app);
import { HttpError } from './kit.mjs';

const ESTADOS = {
  explorando: 'Exploring: arrived recently or browses the page without focus on anything',
  lendo_com_interesse: 'Reading with interest: scrolls calmly and spends time in sections, with no conflict signals',
  hesitando: 'Hesitating: hovers the page main action, goes back and forth, but does not click',
  procurando: 'Looking for something: scrolls up and down several times, jumps between sections, or uses search without finding',
  com_pressa: 'In a hurry: just scrolled the page too fast, without stopping to read',
  frustrado: 'Frustrated: clicks that do nothing, rage clicks (several in a row in the same place), or form submission errors',
  pronto_para_agir: 'Ready to act: clicked the main action or filled a form without errors',
  prestes_a_sair: 'About to leave: the mouse left through the top of the window or returned quickly to the top to leave',
};
const REACOES = {
  nenhuma: 'None: nothing new happened, the visitor is fine, reading or acting without problems; do not interrupt',
  boas_vindas: 'Welcome: the visitor arrived less than 15 seconds ago and the mascot has not spoken yet',
  resumir_pagina: 'Show the page summary, with shortcuts to sections: just scrolled too fast or is looking for something',
  destacar_acao_principal: 'Highlight the page main action: is hesitating near it, or has read enough and did not find the next step',
  convidar_a_rolar: 'Show that there is more content below: has been stopped at the top for a while, without scrolling',
  oferecer_ajuda: 'Offer help: is looking for something and cannot find it',
  acalmar: 'Apologize and help: is frustrated — clicks that did nothing, rage clicks, or form errors',
  segurar_saida: 'Hold the exit warmly: the mouse left through the top of the window or returned quickly to the top',
  chamar_atencao: 'Gently get attention: has been stopped for 20 seconds or more, without touching anything',
  reconhecer_interesse: 'Acknowledge interest: has been reading calmly for a while, without conflict',
};
export const INTENCOES_INFO = {
  estados: {
    explorando: ['🧭', 'exploring'], lendo_com_interesse: ['📖', 'reading with interest'], hesitando: ['🤔', 'hesitating'], procurando: ['🔎', 'looking for something'],
    com_pressa: ['🏃', 'in a hurry'], frustrado: ['😤', 'frustrated'], pronto_para_agir: ['✅', 'ready to act'], prestes_a_sair: ['🚪', 'about to leave'],
  },
  reacoes: Object.keys(REACOES),
};
const QUESTIONS = {
  estado: { type: 'choice', instructions: 'Based on recent behavior, what is this visitor\'s state NOW?', criteria: ESTADOS },
  reacao: { type: 'choice', instructions: 'Which reaction should the page mascot have NOW? Do not repeat reactions already shown; if nothing new happened, or if the mascot was muted, choose none.', criteria: REACOES },
  prob_acao: { type: 'noul', instructions: 'Will this visitor perform this page\'s main action on this visit?', criteria: { true: 'Will perform the main action', false: 'Will not perform the main action' } },
};

const num = (v, max) => { const n = Number(v); return Number.isFinite(n) ? Math.max(0, Math.min(max, Math.round(n * 10) / 10)) : 0; };
const txt = (v, n) => String(v == null ? '' : v).replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, n);
const obj = (v) => (v && typeof v === 'object' && !Array.isArray(v) ? v : {});
const arr = (v) => (Array.isArray(v) ? v : []);

function limpar(raw) {
  const s = obj(raw), p = obj(s.pagina), r = obj(s.rolagem), c = obj(s.cliques), a = obj(s.acao), f = obj(s.formularios), b = obj(s.bit), sa = obj(s.saida);
  return {
    pagina: {
      titulo: txt(p.titulo, 90), contexto: txt(p.contexto, 220), secoes: arr(p.secoes).map((x) => txt(x, 50)).filter(Boolean).slice(0, 10),
      acao_principal: txt(p.acao_principal, 50), secao_atual: txt(p.secao_atual, 50),
    },
    t: num(s.t, 36000),
    rolagem: { max: num(r.max, 100), atual: num(r.atual, 100), inversoes_20s: num(r.inversoes_20s, 99), rapidas_20s: num(r.rapidas_20s, 99), desceu_rapido: !!r.desceu_rapido, subiu_rapido: !!r.subiu_rapido },
    cliques: { total: num(c.total, 9999), raiva: num(c.raiva, 99), mortos: num(c.mortos, 99), sem_efeito: num(c.sem_efeito, 99), ultimo_sem_efeito: txt(c.ultimo_sem_efeito, 50) },
    acao: { passagens: num(a.passagens, 999), segundos: num(a.segundos, 3600), cliques: num(a.cliques, 99) },
    formularios: { focos: num(f.focos, 999), preenchidos: num(f.preenchidos, 99), envios: num(f.envios, 99), erros: num(f.erros, 99) },
    copiou: num(s.copiou, 99),
    ocioso_s: num(s.ocioso_s, 3600),
    saida: { vezes: num(sa.vezes, 99), ha_s: sa.ha_s == null ? null : num(sa.ha_s, 3600) },
    eventos: arr(s.eventos).slice(-8).map((e) => txt(e, 70)).filter(Boolean),
    reacoes: [...new Set(arr(s.reacoes).filter((x) => x in REACOES && x !== 'nenhuma'))].slice(0, 10),
    bit: { falou_ha_s: b.falou_ha_s == null ? null : num(b.falou_ha_s, 36000), falas: num(b.falas, 999), mudo: !!b.mudo },
  };
}

function montarEstado(s) {
  const pg = s.pagina;
  return {
    pagina: {
      titulo: pg.titulo || '(no title)',
      sobre: pg.contexto || 'site without description',
      secoes: pg.secoes.length ? pg.secoes : 'no sections with a title',
      acao_principal: pg.acao_principal ? `button "${pg.acao_principal}"` : 'not identified',
    },
    comportamento_do_visitante: {
      tempo_na_pagina: `${s.t} s`,
      secao_olhando_agora: pg.secao_atual || 'top',
      rolagem: `reached ${s.rolagem.max}% of the page (now at ${s.rolagem.atual}%); ${s.rolagem.inversoes_20s} reversals (up and down) in the last 20 s`
        + (s.rolagem.rapidas_20s ? `; scrolled too fast downward ${s.rolagem.rapidas_20s} time(s) in the last 20 s` : '')
        + (s.rolagem.desceu_rapido ? '; JUST scrolled down the page very fast' : '')
        + (s.rolagem.subiu_rapido ? '; just returned quickly to the top' : ''),
      acao_principal: `mouse passed over it ${s.acao.passagens} time(s) (${s.acao.segundos} s total); clicked ${s.acao.cliques} time(s)`,
      cliques: `${s.cliques.total} clicks; ${s.cliques.raiva} rage burst(s); ${s.cliques.mortos} on things that are not buttons; ${s.cliques.sem_efeito} on buttons that did nothing`
        + (s.cliques.ultimo_sem_efeito ? ` (the last: "${s.cliques.ultimo_sem_efeito}")` : ''),
      formularios: `${s.formularios.focos} field focus(es); ${s.formularios.preenchidos} field(s) filled; ${s.formularios.envios} submission(s); ${s.formularios.erros} validation error(s)`,
      copiou_texto: s.copiou ? `${s.copiou} time(s)` : 'no',
      parado_sem_mexer_ha: `${s.ocioso_s} s`,
      intencao_de_saida: s.saida.vezes ? `the mouse left through the top ${s.saida.vezes} time(s), the last ${s.saida.ha_s ?? 0} s ago` : 'none',
      ultimos_eventos: s.eventos.length ? s.eventos : 'none',
    },
    reacoes_ja_mostradas: s.reacoes.length ? s.reacoes : 'none',
    mascote: s.bit.mudo ? 'muted by the visitor: must not speak' : s.bit.falou_ha_s == null ? 'has not spoken yet' : `spoke ${s.bit.falou_ha_s} s ago (${s.bit.falas} speech(es))`,
  };
}

export function registrarIntencoes(app) {
  app.post('/_jev/intencoes/decidir', async ({ body, jev }) => {
    if (!body || !body.sinais || typeof body.sinais !== 'object') throw new HttpError(400, 'Missing behavior summary.');
    const s = limpar(body.sinais);
    const r = await jev({ state: montarEstado(s), questions: QUESTIONS });
    const a = r.answers;
    const pr = (q) => (q && q.probabilities && q.probabilities[q.choice]) || 0;
    return {
      ok: true,
      estado: { escolha: a.estado.choice, p: pr(a.estado), probabilidades: a.estado.probabilities },
      reacao: { escolha: a.reacao.choice, p: pr(a.reacao) },
      prob_acao: a.prob_acao?.noul ?? 0,
      latency_ms: r.latency_ms, cost: r.cost,
    };
  }, { rate: 60 });
  app.get('/_jev/intencoes/info', () => ({ ok: true, ...INTENCOES_INFO }));
}
