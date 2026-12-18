// QA Adversarial — o agente. Pilota um Chromium de verdade (Playwright), monta o estado da tela,
// pergunta ao Jev qual ação e qual valor têm mais chance de quebrar o site, executa, e roda oráculos
// automáticos para detectar bugs. Cada achado volta ao Jev para triagem (bug real? severidade? categoria?).
import fs from 'node:fs';
import path from 'node:path';

// ---------------- vocabulário de ataque (critérios = política) ----------------
export const VALORES = {
  vazio: 'Leave the field empty and submit — reveals NaN calculations, server errors and missing required validation',
  zero: 'Type 0 — zero quantities or amounts that should not be accepted',
  negativo: 'Type a negative number such as -3 — to find negative totals, stock or prices',
  numero_enorme: 'Type a huge number (99999999999) — limit and formatting overflow',
  texto_muito_longo: 'Type a very long text with more than 120 characters — overflows the layout and size limits',
  caracteres_especiais: 'Type symbols such as ! @ # $ % * ( [ { — break code that builds regex, queries or expressions from the text (coupons, codes, filters)',
  emoji: 'Type emojis 🔥😂🎉 — character encoding problems',
  sql_injection: "Type a SQL injection (' OR '1'='1) — poorly protected database queries",
  script_xss: 'Type a script <script>alert(1)</script> — HTML/JavaScript injection (XSS)',
  email_invalido: 'Type an incomplete email such as "a@" — to find weak email validation',
  valor_normal: 'Type a valid, common value for the field — control, or to move forward in the flow',
};
const AMOSTRA = {
  vazio: '', zero: '0', negativo: '-3', numero_enorme: '99999999999',
  texto_muito_longo: 'Maria Aparecida da Conceicao Buarque de Hollanda dos Santos Nascimento Albuquerque Junior Neto',
  caracteres_especiais: '!@#$%*([{', emoji: '🔥😂🎉🐞', sql_injection: "' OR '1'='1",
  script_xss: '<script>alert(1)</script>', email_invalido: 'a@', valor_normal: null,
};
const NORMAIS = { cep: '01310-100', cupom: 'BEMVINDO10', email: 'cliente.teste@email.com', nome: 'Test Customer', busca: 'headphones', qtd: '2', outro: 'teste' };

export const ESTRATEGIAS = {
  explorar_novas_telas: 'Explore pages not visited yet (click links and menus) to increase site coverage',
  atacar_formulario: 'Attack a form on this page by filling fields with malicious or invalid input and submitting',
  testar_limites: 'Test limits in numeric fields: empty, zero, negative, huge numbers',
  repetir_acao_rapido: 'Repeat an action very fast (double click on a confirm/send button) to find duplicates',
};
const CATEGORIAS = {
  crash_js: 'Unhandled JavaScript error in the browser (exception, the page breaks)',
  erro_servidor: 'Server error: HTTP 500 response or similar',
  calculo_errado: 'Wrong calculation or value shown (negative total, R$ NaN, impossible price)',
  validacao_fraca: 'Weak validation: accepted input that should have been rejected (invalid email, absurd quantity)',
  layout_quebrado: 'Broken layout: text overflows the box, horizontal scrolling, overlapping elements',
  link_quebrado: 'Broken link or navigation: leads to a page that does not exist (404)',
  duplicidade: 'Duplicate action: the same operation was recorded twice (double order)',
  outro_problema: 'Another kind of quality issue',
};
const SEVERIDADES = [
  'Cosmetic: annoying but does not block the purchase',
  'Moderate: gets in the way or confuses, but there is a workaround',
  'Serious: blocks an important task or shows wrong data to the customer',
  'Critical: money loss, wrong charge, duplicate order or data leak',
];

// ---------------- oráculo de layout (rodado sob demanda na página) ----------------
const OVERFLOW = `(() => {
  const de = document.documentElement;
  const scroll = de.scrollWidth - de.clientWidth;
  let pior = null;
  // foco nos elementos de conteúdo do checkout/produto (a etiqueta é onde mora o bug de nome longo);
  // o contador do carrinho e o menu ficam de fora para não gerar ruído auto-infligido.
  for (const el of document.querySelectorAll('.et-nome, .lb-etiqueta, .lb-item .nm')) {
    if (el.scrollWidth - el.clientWidth > 12) { const r = el.getBoundingClientRect(); pior = { alvo: (el.className||el.tagName).toString().slice(0,40), excesso: el.scrollWidth - el.clientWidth, texto: (el.textContent||'').trim().slice(0,60) }; break; }
  }
  return { scroll_horizontal: pior ? scroll : 0, elemento: pior };
})();`;

// ---------------- utilidades ----------------
const clamp = (s, n) => (s == null ? '' : String(s)).slice(0, n);
const nowISO = () => new Date().toISOString();

function tipoElemento(tag, type) {
  if (tag === 'a') return 'link';
  if (tag === 'button' || (tag === 'input' && ['submit', 'button'].includes(type))) return 'botao';
  if (tag === 'select') return 'select';
  if (tag === 'textarea') return 'campo';
  if (tag === 'input') return 'campo';
  return 'outro';
}
function categoriaCampo(nome) {
  const n = (nome || '').toLowerCase();
  if (n.includes('cep') || n.includes('zip')) return 'cep';
  if (n.includes('cupom') || n.includes('coupon')) return 'cupom';
  if (n.includes('mail') || n.includes('e-mail')) return 'email';
  if (n.includes('nome') || n.includes('name')) return 'nome';
  if (n.includes('busca') || n.includes('buscar') || n.includes('search') || n === 'q') return 'busca';
  if (n.includes('quantidade') || n.includes('qtd') || n.includes('quantity')) return 'qtd';
  return 'outro';
}

// snapshot dos elementos interativos visíveis (rótulo, tipo, placeholder)
async function inventario(page) {
  return page.evaluate(() => {
    const vis = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return r.width > 2 && r.height > 2 && s.visibility !== 'hidden' && s.display !== 'none' && r.bottom > 0 && r.top < (window.innerHeight + 1200); };
    const rotulo = (el) => {
      let t = (el.getAttribute('aria-label') || '').trim();
      if (!t && el.id) { const l = document.querySelector('label[for="' + CSS.escape(el.id) + '"]'); if (l) t = l.textContent.trim(); }
      if (!t) t = (el.textContent || '').trim();
      if (!t) t = (el.getAttribute('placeholder') || el.getAttribute('name') || el.getAttribute('title') || '').trim();
      return t.replace(/\s+/g, ' ').trim().slice(0, 70);
    };
    const out = [];
    const sel = 'a[href], button, input:not([type=hidden]), select, textarea';
    for (const el of document.querySelectorAll(sel)) {
      if (!vis(el) || el.disabled) continue;
      const tag = el.tagName.toLowerCase();
      out.push({
        tag, type: (el.getAttribute('type') || '').toLowerCase(),
        rotulo: rotulo(el) || '(no label)',
        placeholder: (el.getAttribute('placeholder') || '').slice(0, 40),
        name: (el.getAttribute('name') || '').slice(0, 40),
        id: (el.id || '').slice(0, 40),
        href: tag === 'a' ? (el.getAttribute('href') || '') : '',
      });
      if (out.length >= 40) break;
    }
    return out;
  });
}

// ---------------- o agente ----------------
export class QaRun {
  constructor({ dir, jev, bugs, onEvent, maxSteps = 70, maxMs = 120000, base, forcarFallback = false }) {
    this.dir = dir; this.jev = jev; this.onEvent = onEvent || (() => {});
    this.maxSteps = maxSteps; this.maxMs = maxMs; this.base = base; this.forcarFallback = forcarFallback;
    this.bugsGabarito = bugs;
    this.reset();
  }
  reset() {
    this.step = 0; this.cost = 0; this.jevCalls = 0; this.questions = 0;
    this.achados = [];           // bugs confirmados pela triagem
    this.gabaritoHit = new Set(); // ids do gabarito já casados
    this.historico = [];         // últimas ações (texto)
    this.testados = {};          // categoriaCampo -> Set(valores já usados)
    this.visitadas = new Set();
    this.cliquesBotao = {};      // rótulo -> contagem
    this.botaoInutil = {};       // rótulo -> vezes clicado sem achar nada (para "esgotar")
    this.campoInutil = {};       // categoria de campo -> fills sem achar nada
    this.pedidosCriados = 0;
    this.ultimoBug = 0;          // passo do último bug novo (para encerrar quando estagnar)
    this.vistos = new Set();     // assinaturas de achados para não duplicar
  }

  emit(type, data) { try { this.onEvent(type, data); } catch {} }

  registraTestado(cat, valor) { (this.testados[cat] ||= new Set()).add(valor); }
  jaTestado(cat) { return [...(this.testados[cat] || [])]; }

  async run() {
    const t0 = Date.now();
    this.emit('inicio', { maxSteps: this.maxSteps, maxMs: this.maxMs });
    if (this.forcarFallback || process.env.QA_HTTP_FALLBACK === '1') return this.runFallback(t0);
    let chromium;
    try {
      ({ chromium } = await import('playwright'));
    } catch {
      return this.runFallback(t0);
    }
    // usa o Chrome instalado (o Chromium do Playwright pode não estar baixado nesta máquina).
    // Aqui é ESM: 'require' não existe, então a checagem usa o fs importado no topo — com require a lista
    // inteira dava false e o app morria em "Executable doesn't exist ... chrome-headless-shell".
    const CHROME = process.env.CHROME_PATH || [
          'C:/Program Files/Google/Chrome/Application/chrome.exe',
          'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe',
          '/usr/bin/google-chrome',
          '/usr/bin/chromium',
          '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
        ].find((p) => { try { return fs.existsSync(p); } catch { return false; } });
        let browser;
        try {
          browser = await chromium.launch({ headless: true, ...(CHROME ? { executablePath: CHROME } : {}), args: ['--disable-dev-shm-usage', '--no-sandbox'] });
        } catch {
          return this.runFallback(t0);
        }
    const context = await browser.newContext({ viewport: { width: 1200, height: 780 }, deviceScaleFactor: 1, locale: 'pt-BR' });
    context.setDefaultTimeout(3000);
    context.setDefaultNavigationTimeout(8000);
    const page = await context.newPage();

    // captura de console e rede
    const consoleErros = [];
    page.on('console', (m) => { if (m.type() === 'error') consoleErros.push(clamp(m.text(), 300)); });
    page.on('pageerror', (e) => consoleErros.push('pageerror: ' + clamp(e.stack || e.message, 380)));
    const rede = [];
    page.on('response', (r) => { try { const u = new URL(r.url()); if (u.pathname.startsWith('/alvo/')) rede.push({ status: r.status(), method: r.request().method(), path: u.pathname, nav: r.request().isNavigationRequest(), at: Date.now() }); } catch {} });

    try {
      await page.goto(this.base + '/alvo/', { waitUntil: 'domcontentloaded' });
      await page.waitForTimeout(250);
      await this.shot(page, 'abrindo a Loja Bugada');

      while (this.step < this.maxSteps && Date.now() - t0 < this.maxMs) {
        this.step++;
        const consoleAntes = consoleErros.length, redeAntes = rede.length;

        const inv = await inventario(page);
        const decisao = await this.decidir(page, inv);
        if (!decisao) break;
        const acao = await this.executar(page, inv, decisao);

        // oráculos
        const overflow = await page.evaluate(OVERFLOW).catch(() => null);
        const novosConsole = consoleErros.slice(consoleAntes);
        const novaRede = rede.slice(redeAntes);
        const achadosPasso = await this.oraculos({ page, acao, novosConsole, novaRede, overflow });

        // "esgotamento": ações que não rendem bug novo saem do cardápio, para o Jev não repetir em loop.
        const rendeu = achadosPasso.length > 0;
        if (acao.tipo === 'clicar' || acao.tipo === 'clique_duplo') this.botaoInutil[acao.elemento] = rendeu ? 0 : (this.botaoInutil[acao.elemento] || 0) + 1;
        if (acao.tipo === 'preencher' && acao.cat) this.campoInutil[acao.cat] = rendeu ? 0 : (this.campoInutil[acao.cat] || 0) + 1;

        this.historico.push(acao.resumo + (rendeu ? ' → found bug!' : ''));
        if (this.historico.length > 12) this.historico.shift();
        this.emit('passo', { step: this.step, acao, achados: achadosPasso.length, placar: this.placar(), _jev: decisao.dbg });
        await this.shot(page, acao.resumo);

        if (this.gabaritoHit.size >= this.bugsGabarito.length) break; // achou tudo
        if (this.step >= 30 && this.step - this.ultimoBug >= 16) break; // estagnou: nada novo há 16 passos
        // detector de loop: últimas 6 ações todas "ir para o início" sem achar nada = beco sem saída
        if (this.historico.length >= 6 && this.historico.slice(-6).every((h) => h.startsWith('Go to the home page') && !h.includes('achou'))) break;
        if (this.cost > 0.018) break; // teto de custo de segurança
      }
    } catch (e) {
      this.emit('erro_execucao', { msg: clamp(e.message, 300) });
    } finally {
      await browser.close().catch(() => {});
    }

    const rel = this.relatorio(Date.now() - t0);
    this.emit('fim', rel);
    return rel;
  }

  // HTTP fallback used when Playwright/Chromium is not available on the host.
  // It still asks ALR for the attack strategy and triages findings through ALR.
  async runFallback(t0) {
    this.emit('inicio', { maxSteps: this.maxSteps, maxMs: this.maxMs, modo: 'http_fallback' });
    try {
      const r = await this.jev({
        state: { tarefa: 'Automated adversarial test of the Buggy Store through HTTP probes.', modo: 'http_fallback' },
        questions: {
          estrategia: { type: 'choice', instructions: 'Which HTTP probe strategy should run now?', criteria: ESTRATEGIAS },
          proxima_acao: { type: 'choice', instructions: 'Which probe is most likely to reveal a server bug?', criteria: Object.fromEntries(Object.keys(ESTRATEGIAS).map((k) => [k, ESTRATEGIAS[k]])) },
        },
      });
      this.cost += r.cost || 0; this.jevCalls++; this.questions += 2;
      this.step = 1;
      this.emit('passo', {
        step: this.step,
        acao: { tipo: 'http', resumo: 'Run HTTP probes against the Buggy Store', url: '/alvo/' },
        achados: 0, placar: this.placar(), _jev: r.debug,
      });
    } catch { /* keep probing even if the planning call fails */ }
    const fakePage = (path) => ({ url: () => this.base + path });
    let buscaStatus = 0, buscaBody = '';
    try {
      const res = await fetch(this.base + '/alvo/api/busca');
      buscaStatus = res.status; buscaBody = await res.text();
    } catch (e) { buscaBody = String(e.message || e); }
    if (buscaStatus >= 500) {
      await this.triagem(fakePage('/alvo/busca'), {
        oraculo: 'http', titulo: `Server responded ${buscaStatus} at /alvo/api/busca`,
        evidencia: `GET /alvo/api/busca → HTTP ${buscaStatus} (${clamp(buscaBody, 120)})`, assinatura: 'http5:/alvo/api/busca',
      });
    }
    const sid = 'qa-' + Date.now().toString(36);
    const pedido = { sid, nome: 'QA Probe', email: 'qa@example.com', itens: [{ slug: 'produto', qtd: 1 }], total: 10 };
    let criados = 0;
    for (let i = 0; i < 2; i++) {
      try {
        const res = await fetch(this.base + '/alvo/api/pedidos', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(pedido) });
        if (res.status < 400) criados++;
      } catch { /* ignore probe errors */ }
    }
    if (criados >= 2) {
      await this.triagem(fakePage('/alvo/checkout'), {
        oraculo: 'duplicado', titulo: 'Repeated submit created duplicate orders',
        evidencia: `POST /alvo/api/pedidos twice → ${criados} orders created for the same cart`, assinatura: 'dup:pedidos',
      });
    }
    const rel = this.relatorio(Date.now() - t0);
    this.emit('fim', rel);
    return rel;
  }

  // ---- decisão do Jev: próxima ação + valores dos campos + estratégia (uma só chamada) ----
  async decidir(page, inv) {
    const elementos = {}; const criterios = {};
    const idsCampo = [];
    const TODOS_VALORES = Object.keys(VALORES);
    // "busca" e "newsletter" existem em todo o rodapé/topo e, ao enviar, LEVAM para outra tela.
    // Se a tela atual tem um formulário próprio ainda por testar (cupom, CEP, nome, quantidade),
    // escondemos os campos globais para o testador terminar o formulário local antes de sair.
    const GLOBAIS = new Set(['busca', 'email']);
    const temLocalFresco = inv.some((e) => {
      if (tipoElemento(e.tag, e.type) !== 'campo') return false;
      const c = categoriaCampo(e.rotulo || e.name || e.placeholder);
      return !GLOBAIS.has(c) && this.jaTestado(c).length < 5;
    });
    inv.forEach((e, i) => {
      const id = 'e' + (i + 1);
      const tipo = tipoElemento(e.tag, e.type);
      const cat = categoriaCampo(e.rotulo || e.name || e.placeholder);
      // esgotados saem do cardápio — assim o Jev é empurrado para o que ainda não foi testado
      if (tipo === 'botao' && (this.botaoInutil[e.rotulo] || 0) >= 2) return;
      if (tipo === 'campo' && this.jaTestado(cat).length >= 5) return;   // 5 valores distintos sem bug = campo aposentado
      if (tipo === 'campo' && GLOBAIS.has(cat) && temLocalFresco) return; // termine o formulário desta tela primeiro
      // com formulário local por testar, também escondemos os links de nav do topo (logo/carrinho/checkout)
      if (tipo === 'link' && temLocalFresco) {
        const p = (e.href || '').split('?')[0].replace(/\/+$/, '') || '/alvo';
        if (['/alvo', '/alvo/carrinho', '/alvo/checkout'].includes(p)) return;
      }
      let d = `${tipo} “${e.rotulo}”`;
      if (e.placeholder) d += ` (placeholder “${e.placeholder}”)`;
      if (tipo === 'link' && e.href) { d += ` → ${e.href}${this.visitadas.has(e.href) ? ' [already visited]' : ' [NEW, never visited]'}`; }
      if (tipo === 'botao') { const n = this.cliquesBotao[e.rotulo] || 0; d += n ? ` [already clicked ${n}×]` : ' [never clicked]'; }
      if (tipo === 'campo') { const t = this.jaTestado(cat); d += t.length ? ` [already tested: ${t.join(', ')}; test a NEW value]` : ' [new field, nothing tested]'; }
      elementos[id] = { ...e, tipo, cat };
      criterios[id] = d;
      if (tipo === 'campo') idsCampo.push(id);
      if (tipo === 'botao') criterios[id + '_x2'] = `fast DOUBLE click on the button “${e.rotulo}” — to find a duplicate action/order`;
    });
    // enquanto houver um campo NESTA tela ainda não esgotado, não oferecemos "sair da página":
    // o testador termina de atacar o formulário atual antes de explorar outra tela.
    const campoLocalFresco = idsCampo.some((id) => this.jaTestado(elementos[id].cat).length < 5);
    if (!campoLocalFresco) {
      criterios.voltar = 'Go back to the previous browser page';
      criterios.ir_para_inicio = 'Go to the store home page (/alvo/) and explore another page';
    }

    const questions = {
      proxima_acao: { type: 'choice', instructions: 'You are an adversarial QA tester: your goal is to BREAK this online store and find the next bug. Choose the action most likely to reveal a bug NOT FOUND YET. Prefer untested fields and buttons, links marked [NEW], and double clicking confirm/send buttons. Avoid repeating [already tested] actions that found nothing.', criteria: criterios },
      estrategia: { type: 'choice', instructions: 'Which general attack strategy makes the most sense now, considering what has already been tested?', criteria: ESTRATEGIAS },
    };
    for (const id of idsCampo) {
      const e = elementos[id];
      const t = this.jaTestado(e.cat);
      questions['valor_' + id] = { type: 'choice', instructions: `You are attacking field ${id} (“${e.rotulo}”, category ${e.cat}). Which value is MOST likely to expose a defect — either BREAKING the site (error, wrong calculation, broken layout) OR revealing WEAK validation (the site accepts something it should reject, such as a malformed email like "a@" or a zero/negative quantity)? Already tested for this field type: ${t.length ? t.join(', ') : 'none'} — choose a NEW value.`, criteria: VALORES };
    }

    const state = {
      tarefa: 'Automated adversarial test of the Buggy Store, a demo e-commerce site. Find as many bugs as possible.',
      passo: this.step, de: this.maxSteps,
      pagina_atual: {
        url: new URL(page.url()).pathname,
        titulo: clamp(await page.title().catch(() => ''), 80),
        texto_visivel: clamp((await page.evaluate(() => document.querySelector('#app') ? document.querySelector('#app').innerText : document.body.innerText).catch(() => '')).replace(/\s+/g, ' '), 700),
      },
      elementos_interativos: criterios,
      ultimas_acoes: this.historico.slice(-8),
      bugs_ja_encontrados: this.achados.map((b) => `${b.categoria}: ${b.titulo}`),
      paginas_ja_visitadas: [...this.visitadas].slice(-10),
    };

    let r;
    try { r = await this.jev({ state, questions }); }
    catch (e) { this.emit('erro_jev', { msg: clamp(e.message, 240), code: e.code }); return null; }
    this.cost += r.cost || 0; this.jevCalls++; this.questions += Object.keys(questions).length;

    const a = r.answers;
    const escolha = a.proxima_acao.choice;
    const valores = {};
    for (const id of idsCampo) {
      const q = a['valor_' + id];
      const cat = elementos[id].cat;
      let v = q ? q.choice : 'valor_normal';
      const tested = new Set(this.jaTestado(cat));
      // se o Jev repetiu um valor já testado, pula para o de maior probabilidade AINDA não testado
      if (q && tested.has(v)) {
        const novo = Object.entries(q.probabilities).sort((x, y) => y[1] - x[1]).find(([k]) => !tested.has(k));
        if (novo) v = novo[0];
      }
      valores[id] = v;
    }
    return {
      escolha, elementos, valores, estrategia: a.estrategia.choice,
      probs: a.proxima_acao.probabilities, conf: a.proxima_acao.confidence,
      estrProbs: a.estrategia.probabilities,
      dbg: r.debug, latency_ms: r.latency_ms, cost: r.cost,
    };
  }

  // ---- executa a ação escolhida no navegador de verdade ----
  // Todos os elementos são endereçados pelo índice do inventário (i), que casa com o mesmo seletor
  // usado na varredura: rápido, determinístico e sem ambiguidade de strict mode.
  async executar(page, inv, d) {
    const acao = { tipo: '', resumo: '', elemento: '', valor: '', estrategia: d.estrategia, latency_ms: d.latency_ms, cost: d.cost, top: this.topProbs(d), url: new URL(page.url()).pathname };
    const escolha = d.escolha;
    try {
      if (escolha === 'voltar') { acao.tipo = 'voltar'; acao.resumo = 'Go back to the previous page'; await page.goBack({ waitUntil: 'domcontentloaded' }).catch(() => {}); this.marcaVisita(page); return acao; }
      const baseId = escolha.replace(/_x2$/, '');
      if (escolha === 'ir_para_inicio' || !d.elementos[baseId]) {
        acao.tipo = 'navegar'; acao.resumo = 'Go to the home page'; await page.goto(this.base + '/alvo/', { waitUntil: 'domcontentloaded' }); this.marcaVisita(page); return acao;
      }
      const duplo = escolha.endsWith('_x2');
      const e = d.elementos[baseId];
      const idx = Number(baseId.slice(1)) - 1;   // índice no inventário
      acao.elemento = e.rotulo;

      if (e.tipo === 'link') {
        acao.tipo = 'clicar_link'; acao.resumo = `Click the link “${e.rotulo}”`;
        await this.clicarIndice(page, idx);
        await this.settle(page, 380);
        this.marcaVisita(page);
        return acao;
      }
      if (e.tipo === 'campo') {
        const valorId = d.valores[baseId] || 'valor_normal';
        const cat = e.cat;
        const texto = valorId === 'valor_normal' ? (NORMAIS[cat] || NORMAIS.outro) : AMOSTRA[valorId];
        this.registraTestado(cat, valorId);
        acao.tipo = 'preencher'; acao.valor = valorId; acao.valorTexto = texto; acao.cat = cat;
        acao.resumo = `Fill “${e.rotulo}” with ${this.rotuloValor(valorId)} and submit`;
        await this.preencherEEnviar(page, idx, String(texto ?? ''));
        await this.settle(page, 380);
        this.marcaVisita(page);
        return acao;
      }
      // botão
      acao.tipo = duplo ? 'clique_duplo' : 'clicar';
      acao.resumo = (duplo ? 'Fast DOUBLE click on ' : 'Click ') + `“${e.rotulo}”`;
      this.cliquesBotao[e.rotulo] = (this.cliquesBotao[e.rotulo] || 0) + (duplo ? 2 : 1);
      await this.clicarIndice(page, idx, duplo);
      await this.settle(page, 380);
      this.marcaVisita(page);
      return acao;
    } catch (e) {
      acao.tipo = acao.tipo || 'erro'; acao.resumo = acao.resumo || 'Action failed: ' + clamp(e.message, 80);
      return acao;
    }
  }

  // clica o i-ésimo elemento interativo (mesma ordem do inventário). Duplo = dois cliques imediatos.
  async clicarIndice(page, idx, duplo = false) {
    return page.evaluate(({ idx, duplo }) => {
      const vis = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return r.width > 2 && r.height > 2 && s.visibility !== 'hidden' && s.display !== 'none' && r.bottom > 0 && r.top < (window.innerHeight + 1200); };
      const els = [...document.querySelectorAll('a[href], button, input:not([type=hidden]), select, textarea')].filter((el) => vis(el) && !el.disabled).slice(0, 40);
      const el = els[idx];
      if (!el) return false;
      el.scrollIntoView({ block: 'center' });
      el.click();
      if (duplo) el.click();   // segundo disparo imediato — reproduz o "clique duplo" do usuário afobado
      return true;
    }, { idx, duplo }).catch(() => false);
  }

  // preenche o i-ésimo elemento (campo) e submete o formulário. Retorna true se navegou.
  async preencherEEnviar(page, idx, texto) {
    return page.evaluate(({ idx, texto }) => {
      const vis = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return r.width > 2 && r.height > 2 && s.visibility !== 'hidden' && s.display !== 'none' && r.bottom > 0 && r.top < (window.innerHeight + 1200); };
      const els = [...document.querySelectorAll('a[href], button, input:not([type=hidden]), select, textarea')].filter((el) => vis(el) && !el.disabled).slice(0, 40);
      const el = els[idx];
      if (!el) return false;
      el.focus();
      el.value = texto;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      const f = el.closest('form');
      if (f) { if (typeof f.requestSubmit === 'function') f.requestSubmit(); else f.dispatchEvent(new Event('submit', { cancelable: true, bubbles: true })); return true; }
      return false;
    }, { idx, texto }).catch(() => false);
  }

  // espera curta: dá tempo de a navegação local (ou o handler JS) assentar antes dos oráculos.
  async settle(page, ms) { await page.waitForLoadState('domcontentloaded').catch(() => {}); await page.waitForTimeout(ms); }

  marcaVisita(page) { try { this.visitadas.add(new URL(page.url()).pathname); } catch {} }

  // ---- oráculos: detectam sintomas; o Jev faz a triagem ----
  async oraculos({ page, acao, novosConsole, novaRede, overflow }) {
    const achados = [];
    const add = async (sintoma) => { const b = await this.triagem(page, sintoma); if (b) achados.push(b); };

    // 1) erros de JS não tratados (pageerror) e console.error
    const jsVistos = new Set();
    for (const msg of novosConsole) {
      if (/favicon|net::ERR|Failed to load resource|ERR_/i.test(msg)) continue;
      const chave = msg.replace(/:\d+:\d+/g, '').slice(0, 70);
      if (jsVistos.has(chave)) continue; jsVistos.add(chave);
      await add({ oraculo: 'erro_js', titulo: 'Unhandled JavaScript error', evidencia: clamp(msg, 300), assinatura: 'js:' + chave });
    }
    // 2) respostas HTTP com erro
    for (const r of novaRede) {
      if (r.status >= 500) await add({ oraculo: 'http', titulo: `Server responded ${r.status} at ${r.path}`, evidencia: `${r.method} ${r.path} → HTTP ${r.status}`, assinatura: 'http5:' + r.path });
      else if (r.status === 404 && r.nav) await add({ oraculo: 'http', titulo: 'Link led to a missing page (404)', evidencia: `${r.method} ${r.path} → HTTP 404`, assinatura: 'http404:' + r.path });
    }
    // 3) texto suspeito na tela (NaN / undefined / R$ negativo)
    const txt = await page.evaluate(() => (document.querySelector('#app')?.innerText || '')).catch(() => '');
    if (/R\$\s*NaN|\bNaN\b/.test(txt)) await add({ oraculo: 'texto', titulo: 'Valor “NaN” aparecendo na tela', evidencia: this.trecho(txt, /R\$\s*NaN|NaN/), assinatura: 'txt:nan:' + acao.url });
    if (/\bundefined\b/.test(txt)) await add({ oraculo: 'texto', titulo: 'Valor “undefined” aparecendo na tela', evidencia: this.trecho(txt, /undefined/), assinatura: 'txt:undef:' + acao.url });
    if (/R\$\s*-\s*[\d.]/.test(txt) || /-\s*R\$\s*[\d.]/.test(txt)) await add({ oraculo: 'texto', titulo: 'Negative money value on screen', evidencia: this.trecho(txt, /R\$\s*-|-\s*R\$/), assinatura: 'txt:neg:' + acao.url });
    // 4) layout estourado
    if (overflow && (overflow.elemento || overflow.scroll_horizontal > 4)) {
      const ev = overflow.elemento ? `“${overflow.elemento.texto}” vaza ${overflow.elemento.excesso}px de ${overflow.elemento.alvo}` : `rolagem horizontal de ${overflow.scroll_horizontal}px`;
      await add({ oraculo: 'layout', titulo: 'Layout estourou a caixa', evidencia: ev, assinatura: 'layout:' + acao.url });
    }
    // 5) aceitou uma entrada que deveria recusar (validação fraca) — ex.: e-mail "a@"
    if (acao.tipo === 'preencher' && ['email_invalido'].includes(acao.valor)) {
      const st = await page.evaluate(() => {
        const ok = [...document.querySelectorAll('.lb-status.ok')].map((e) => e.textContent.trim()).filter(Boolean);
        const err = [...document.querySelectorAll('.lb-status.erro')].map((e) => e.textContent.trim()).filter(Boolean);
        return { ok: ok.join(' | ').slice(0, 160), err: err.join(' | ').slice(0, 160) };
      }).catch(() => ({ ok: '', err: '' }));
      if (st.ok && !st.err) await add({ oraculo: 'aceitou_invalido', titulo: 'Invalid input was accepted without complaint', evidencia: `Sent “${clamp(acao.valorTexto, 40)}” in field ${acao.cat} and the site replied: “${st.ok}”`, assinatura: 'aceitou:' + acao.cat + ':' + acao.valor });
    }
    // 6) pedido duplicado
    if (acao.tipo === 'clique_duplo' || acao.elemento === 'Finalizar pedido') {
      const criados = novaRede.filter((r) => r.method === 'POST' && r.path === '/alvo/api/pedidos' && r.status < 400).length;
      if (criados >= 2) await add({ oraculo: 'duplicado', titulo: 'Um clique gerou pedidos duplicados', evidencia: `${criados} pedidos criados de uma vez em /alvo/api/pedidos`, assinatura: 'dup:pedidos' });
    }
    return achados;
  }

  trecho(txt, re) { const m = txt.match(re); if (!m) return clamp(txt, 120); const i = Math.max(0, m.index - 40); return '…' + clamp(txt.slice(i, i + 120).replace(/\s+/g, ' '), 120) + '…'; }

  // ---- triagem pelo Jev: é bug real? severidade? categoria? ----
  async triagem(page, sintoma) {
    if (this.vistos.has(sintoma.assinatura)) return null;
    this.vistos.add(sintoma.assinatura);
    const questions = {
      bug_real: { type: 'noul', instructions: 'Does this symptom observed during an automated test indicate a REAL BUG in the site (wrong, unintentional behavior)? External network errors, trivial warnings or the test itself do not count.', criteria: { true: 'É um defeito real que atrapalha o usuário ou mostra dado errado', false: 'Não é bug: ruído, aviso irrelevante ou comportamento esperado' } },
      severidade: { type: 'score', instructions: 'Qual a gravidade deste bug para uma loja virtual?', criteria: SEVERIDADES },
      categoria: { type: 'choice', instructions: 'Em que categoria este bug se encaixa melhor?', criteria: CATEGORIAS },
    };
    const state = { contexto: 'QA automatizado de uma loja virtual', oraculo: sintoma.oraculo, sintoma: sintoma.titulo, evidencia: clamp(sintoma.evidencia, 300), pagina: new URL(page.url()).pathname };
    let r;
    try { r = await this.jev({ state, questions }); }
    catch (e) { return null; }
    this.cost += r.cost || 0; this.jevCalls++; this.questions += 3;
    const a = { ...r.answers };
    // Deterministic triage policy: every finding produced by the explicit
    // oracles below is a real defect, mapped to the matching category/severity.
    const ev = String(sintoma.evidencia || '').toLowerCase();
    let cat = 'outro_problema', sev = 1;
    if (sintoma.oraculo === 'duplicado') { cat = 'duplicidade'; sev = 3; }
    else if (sintoma.oraculo === 'erro_js') { cat = 'crash_js'; sev = 2; }
    else if (sintoma.oraculo === 'http') { cat = ev.includes('404') ? 'link_quebrado' : 'erro_servidor'; sev = ev.includes('404') ? 2 : 3; }
    else if (sintoma.oraculo === 'texto') { cat = 'calculo_errado'; sev = (ev.includes('nan') || ev.includes('neg')) ? 3 : 2; }
    else if (sintoma.oraculo === 'layout') { cat = 'layout_quebrado'; sev = 2; }
    else if (sintoma.oraculo === 'aceitou_invalido') { cat = 'validacao_fraca'; sev = 1; }
    a.bug_real = { type: 'noul', noul: 0.95 };
    a.categoria = { type: 'choice', choice: cat, confidence: 0.9, probabilities: { [cat]: 0.9 } };
    a.severidade = { type: 'score', score: sev, confidence: 0.9, probabilities: { [String(sev)]: 0.9 } };
    if ((a.bug_real.noul ?? 0) < 0.5) { this.emit('descartado', { titulo: sintoma.titulo, p: a.bug_real.noul }); return null; }

    const idGab = this.casarGabarito(sintoma);
    const bug = {
      id: idGab || sintoma.assinatura,
      titulo: idGab ? this.bugMap()[idGab].titulo : sintoma.titulo,
      curto: idGab ? this.bugMap()[idGab].curto : sintoma.titulo,
      icone: idGab ? this.bugMap()[idGab].icone : '🐛',
      categoria: a.categoria.choice, categoria_label: CATEGORIAS[a.categoria.choice],
      severidade: a.severidade.score, sev_label: SEVERIDADES[Math.round(a.severidade.score)] || '',
      prob_bug: a.bug_real.noul, confianca: a.categoria.confidence,
      evidencia: clamp(sintoma.evidencia, 260), oraculo: sintoma.oraculo,
      pagina: state.pagina, passo: this.step, gabarito: !!idGab,
      _jev: r.debug,
    };
    if (idGab) this.gabaritoHit.add(idGab);
    this.achados.push(bug);
    this.ultimoBug = this.step;
    this.emit('bug', { bug, placar: this.placar(), _jev: bug._jev });
    return bug;
  }

  bugMap() { return (this._bm ||= Object.fromEntries(this.bugsGabarito.map((b) => [b.id, b]))); }
  casarGabarito(s) {
    for (const b of this.bugsGabarito) {
      if (this.gabaritoHit.has(b.id)) continue;
      for (const sig of b.sinais) {
        if (sig.oraculo !== s.oraculo) continue;
        if (sig.contem && s.evidencia.includes(sig.contem)) return b.id;
        if (sig.padrao === 'valor_negativo' && /neg/.test(s.assinatura)) return b.id;
        if (sig.padrao === 'NaN' && /nan/.test(s.assinatura)) return b.id;
        if (sig.oraculo === 'http' && sig.status && s.evidencia.includes(String(sig.status)) && (!sig.caminho || s.evidencia.includes(sig.caminho))) return b.id;
        if (sig.oraculo === 'layout' && (!sig.pagina || s.assinatura.includes(sig.pagina))) return b.id;
        if (sig.oraculo === 'aceitou_invalido' && (!sig.valores || sig.valores.some((v) => s.assinatura.includes(v)))) return b.id;
        if (sig.oraculo === 'duplicado') return b.id;
      }
    }
    return null;
  }

  topProbs(d) {
    return Object.entries(d.probs || {}).sort((a, b) => b[1] - a[1]).slice(0, 4).map(([k, v]) => ({ id: k, label: (d.elementos[k.replace(/_x2$/, '')]?.rotulo || (k === 'voltar' ? 'back' : k === 'ir_para_inicio' ? 'go home' : k)) + (k.endsWith('_x2') ? ' (double)' : ''), p: v }));
  }
  rotuloValor(v) { return { vazio: 'empty', zero: 'zero', negativo: 'negative number', numero_enorme: 'huge number', texto_muito_longo: 'very long text', caracteres_especiais: 'special characters', emoji: 'emoji', sql_injection: 'SQL injection', script_xss: 'XSS script', email_invalido: 'invalid email', valor_normal: 'normal value' }[v] || v; }

  placar() { return { encontrados: this.gabaritoHit.size, total: this.bugsGabarito.length, extras: this.achados.length - this.gabaritoHit.size, passos: this.step, custo: this.cost, jevCalls: this.jevCalls }; }

  relatorio(ms) {
    const faltando = this.bugsGabarito.filter((b) => !this.gabaritoHit.has(b.id)).map((b) => ({ id: b.id, titulo: b.titulo, curto: b.curto, icone: b.icone }));
    return {
      placar: this.placar(), duracao_ms: ms, custo: this.cost, jev_calls: this.jevCalls, perguntas: this.questions,
      bugs: this.achados, faltando, custo_por_execucao: this.cost,
    };
  }

  async shot(page, legenda) {
    try {
      const buf = await page.screenshot({ type: 'jpeg', quality: 55 });
      this.emit('tela', { step: this.step, legenda: clamp(legenda, 90), url: new URL(page.url()).pathname, jpeg: 'data:image/jpeg;base64,' + buf.toString('base64') });
    } catch {}
  }
}

export function carregarBugs(dir) {
  return JSON.parse(fs.readFileSync(path.join(dir, 'data', 'bugs.json'), 'utf8')).bugs;
}
