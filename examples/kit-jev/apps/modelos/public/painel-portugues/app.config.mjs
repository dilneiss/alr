// Plain-Language Dashboard — ask a question and the dashboard filters and charts existing columns without generating SQL.
// To adapt: replace SALES with your data and update the decision options.

// ---------- sample data: Torra Boa, an online specialty coffee shop (Jan–Sep 2026) ----------
const MESES = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep'];
const REGIOES = { sudeste: 'Southeast', sul: 'South', nordeste: 'Northeast', centro_oeste: 'Central-West', norte: 'North' };
const PRODUTOS = { graos: 'Whole-bean coffee', capsulas: 'Coffee pods', kits: 'Gift sets', acessorios: 'Accessories' };
const CANAIS = { site: 'Site', app: 'App', marketplace: 'Marketplace', whatsapp: 'WhatsApp' };
const PESO = {
  regiao: { sudeste: 0.46, sul: 0.19, nordeste: 0.18, centro_oeste: 0.1, norte: 0.07 },
  produto: { graos: 0.44, capsulas: 0.31, kits: 0.15, acessorios: 0.1 },
  canal: { site: 0.41, app: 0.27, marketplace: 0.22, whatsapp: 0.1 },
};
const CRESCE = { nordeste: 0.045, norte: 0.05, sudeste: 0.01, sul: 0, centro_oeste: 0.02, app: 0.05, marketplace: -0.015, site: 0.005, whatsapp: 0.03 };  // per month
const AFINIDADE = { whatsapp: { kits: 2.4, acessorios: 1.2 }, app: { capsulas: 1.7, kits: 0.6 }, marketplace: { acessorios: 1.9, graos: 0.8 }, site: {} };
const PRECO = { graos: 58, capsulas: 36, kits: 149, acessorios: 112 };
const SAZONAL = [0.82, 0.78, 0.9, 0.93, 1.04, 0.97, 1.02, 1.08, 1.12];
const TAXA_NOVOS = { site: 0.34, app: 0.12, marketplace: 0.41, whatsapp: 0.22 };
const ruido = (...k) => { let h = 7; for (const c of k.join('|')) h = (h * 31 + c.charCodeAt(0)) % 1000003; return 0.86 + (h % 280) / 1000; };  // deterministic, no Math.random

const VENDAS = [];
MESES.forEach((_, m) => {
  for (const r of Object.keys(REGIOES)) for (const p of Object.keys(PRODUTOS)) for (const c of Object.keys(CANAIS)) {
    const base = 4300 * SAZONAL[m] * PESO.regiao[r] * PESO.produto[p] * PESO.canal[c] * (AFINIDADE[c][p] || 1);
    const pedidos = Math.round(base * (1 + CRESCE[r]) ** m * (1 + CRESCE[c]) ** m * ruido(m, r, p, c));
    VENDAS.push({ mes: m, regiao: r, produto: p, canal: c, pedidos, faturamento: Math.round(pedidos * PRECO[p] * ruido(c, p, m, r)), novos: Math.round(pedidos * TAXA_NOVOS[c] * ruido(r, c, m)) });
  }
});

// ---------- Aggregation: this code sums the data; Jev only selects filters. ----------
const PERIODOS = { ultimo_mes: [8], trimestre: [6, 7, 8], ano: [0, 1, 2, 3, 4, 5, 6, 7, 8] };
const ROTULO_PERIODO = { ultimo_mes: 'Sep 2026', trimestre: 'Jul–Sep 2026', ano: 'Jan–Sep 2026' };
const GRUPO = { por_mes: (v) => v.mes, por_regiao: (v) => v.regiao, por_produto: (v) => v.produto, por_canal: (v) => v.canal };
const NOME = { por_mes: (k) => MESES[k], por_regiao: (k) => REGIOES[k], por_produto: (k) => PRODUTOS[k], por_canal: (k) => CANAIS[k] };
const medida = (metrica, g) => (metrica === 'faturamento' ? g.faturamento : metrica === 'pedidos' ? g.pedidos : metrica === 'ticket_medio' ? g.faturamento / Math.max(1, g.pedidos) : g.novos);

function agregar(metrica, quebra, regiao, periodo) {
  const meses = PERIODOS[periodo] || PERIODOS.ano;
  const linhas = VENDAS.filter((v) => meses.includes(v.mes) && (regiao === 'todas' || v.regiao === regiao));
  const grupos = new Map();
  const soma = { pedidos: 0, faturamento: 0, novos: 0 };
  for (const v of linhas) {
    const k = (GRUPO[quebra] || GRUPO.por_mes)(v);
    const g = grupos.get(k) || { pedidos: 0, faturamento: 0, novos: 0 };
    for (const c of ['pedidos', 'faturamento', 'novos']) { g[c] += v[c]; soma[c] += v[c]; }
    grupos.set(k, g);
  }
  let itens = [...grupos].map(([k, g]) => ({ k, rotulo: (NOME[quebra] || NOME.por_mes)(k), valor: medida(metrica, g) }));
  if (quebra === 'por_mes') itens.sort((a, b) => a.k - b.k); else itens.sort((a, b) => b.valor - a.valor);
  return { itens, total: medida(metrica, soma) };
}

// ---------- Formatting and chart (SVG) ----------
const n0 = (v, d = 0) => Number(v || 0).toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
function curto(metrica, v) {
  if (metrica === 'ticket_medio') return n0(v, 2);
  if (metrica === 'faturamento') return v >= 1e6 ? n0(v / 1e6, 2) + ' million' : n0(v / 1e3, v >= 1e5 ? 0 : 1) + ' thousand';
  return n0(v);
}
const longo = (metrica, v) => (metrica === 'faturamento' || metrica === 'ticket_medio' ? 'R$ ' : '') + (metrica === 'ticket_medio' ? n0(v, 2) : metrica === 'faturamento' ? curto(metrica, v) : n0(v));
const UNIDADE = { faturamento: 'in R$', pedidos: 'orders', ticket_medio: 'R$ per order', clientes_novos: 'new customers' };

const W = 520;
const GRAD = (vertical) => `<defs><linearGradient id="pp-grad-${vertical ? 'v' : 'h'}" x1="0" y1="${vertical ? 1 : 0}" x2="${vertical ? 0 : 1}" y2="0"><stop offset="0" style="stop-color:var(--mj-acento)"/><stop offset="1" style="stop-color:var(--mj-acento2)"/></linearGradient></defs>`;

function colunas(itens, metrica) {
  const H = 232, topo = 24, base = 28, n = itens.length;
  const max = Math.max(...itens.map((x) => x.valor), 1);
  const passo = (W - 16) / n, larg = Math.min(70, passo * 0.62);
  const maior = itens.reduce((a, b) => (b.valor > a.valor ? b : a), itens[0]);
  let s = '';
  for (let g = 1; g <= 3; g++) { const y = (topo + (H - topo - base) * (1 - g / 3)).toFixed(1); s += `<line x1="8" x2="${W - 8}" y1="${y}" y2="${y}" style="stroke:var(--mj-borda2);stroke-dasharray:3 5"/>`; }
  itens.forEach((it, i) => {
    const h = Math.max(3, ((H - topo - base) * it.valor) / max);
    const x = 8 + passo * i + (passo - larg) / 2, y = H - base - h, cx = (x + larg / 2).toFixed(1);
    s += `<rect x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${larg.toFixed(1)}" height="${h.toFixed(1)}" rx="6" style="fill:url(#pp-grad-v);opacity:${it === maior ? 1 : 0.7}"/>`;
    s += `<text x="${cx}" y="${(y - 7).toFixed(1)}" text-anchor="middle" style="font:600 11px var(--mj-mono);fill:var(--mj-texto)">${curto(metrica, it.valor)}</text>`;
    s += `<text x="${cx}" y="${H - 9}" text-anchor="middle" style="font:500 12px var(--mj-f);fill:var(--mj-mudo)">${it.rotulo}</text>`;
  });
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Column chart">${GRAD(true)}${s}</svg>`;
}

function barras(itens, metrica, total) {
  const lin = 38, H = itens.length * lin + 4, rot = 116, fim = 112;
  const max = Math.max(...itens.map((x) => x.valor), 1);
  const somavel = metrica !== 'ticket_medio';
  const maior = itens.reduce((a, b) => (b.valor > a.valor ? b : a), itens[0]);
  let s = '';
  itens.forEach((it, i) => {
    const y = 4 + i * lin, w = Math.max(4, ((W - rot - fim) * it.valor) / max);
    s += `<text x="${rot - 10}" y="${y + 21}" text-anchor="end" style="font:500 13px var(--mj-f);fill:var(--mj-mudo)">${it.rotulo}</text>`;
    s += `<rect x="${rot}" y="${y + 6}" width="${w.toFixed(1)}" height="22" rx="6" style="fill:url(#pp-grad-h);opacity:${it === maior ? 1 : 0.7}"/>`;
    s += `<text x="${(rot + w + 8).toFixed(1)}" y="${y + 22}" style="font:650 12px var(--mj-mono);fill:var(--mj-texto)">${curto(metrica, it.valor)}${somavel && total ? `<tspan style="fill:var(--mj-dim);font-weight:500"> · ${n0((it.valor / total) * 100)}%</tspan>` : ''}</text>`;
  });
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Bar chart">${GRAD(false)}${s}</svg>`;
}

const OPCOES = {
  metrica: [
    { id: 'faturamento', rotulo: 'Revenue', icone: '💰', desc: 'sales value in Brazilian reais: “how much did we sell,” “revenue,” or “sales in R$”' },
    { id: 'pedidos', rotulo: 'Orders', icone: '📦', desc: 'number of orders or purchases' },
    { id: 'ticket_medio', rotulo: 'Average order value', icone: '🎟️', desc: 'average value of each order' },
    { id: 'clientes_novos', rotulo: 'New customers', icone: '🌱', desc: 'number of people buying for the first time' },
    { id: 'nao_tem', rotulo: 'Unavailable metric', icone: '🙅', desc: 'a metric this dashboard does not have: profit, margin, costs, inventory, returns, reviews, or visits' },
  ],
  quebra: [
    { id: 'por_mes', rotulo: 'by month', icone: '📈', desc: 'month-by-month changes or trends' },
    { id: 'por_regiao', rotulo: 'by region', icone: '🗺️', desc: 'compare the regions of Brazil' },
    { id: 'por_produto', rotulo: 'by product', icone: '☕', desc: 'compare products: whole-bean coffee, pods, gift sets, and accessories' },
    { id: 'por_canal', rotulo: 'by channel', icone: '🛒', desc: 'compare sales channels: website, app, marketplace, or WhatsApp' },
  ],
  regiao: [
    { id: 'todas', rotulo: 'All Brazil', icone: '🇧🇷', desc: 'no region filter' },
    { id: 'sul', rotulo: 'South', icone: '📍', desc: 'Paraná, Santa Catarina, Rio Grande do Sul' },
    { id: 'sudeste', rotulo: 'Southeast', icone: '📍', desc: 'São Paulo, Rio de Janeiro, Minas Gerais, Espírito Santo' },
    { id: 'nordeste', rotulo: 'Northeast', icone: '📍', desc: 'Bahia, Pernambuco, Ceará, Maranhão, Paraíba, Rio Grande do Norte, Alagoas, Sergipe, Piauí' },
    { id: 'norte', rotulo: 'North', icone: '📍', desc: 'Amazonas, Pará, Acre, Rondônia, Roraima, Amapá, Tocantins' },
    { id: 'centro_oeste', rotulo: 'Central-West', icone: '📍', desc: 'Goiás, Mato Grosso, Mato Grosso do Sul, and the Federal District' },
  ],
  periodo: [
    { id: 'ultimo_mes', rotulo: 'Last month', icone: '🗓️', desc: 'September 2026, the latest closed month' },
    { id: 'trimestre', rotulo: 'Quarter', icone: '📆', desc: 'July through September 2026, the latest three closed months' },
    { id: 'ano', rotulo: 'Year', icone: '📅', desc: 'January through September 2026' },
  ],
};

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

export default {
  id: 'painel-portugues',
  titulo: 'A Dashboard in Plain Words',
  emoji: '📊',
  categoria: 'imediata',
  ordem: 4,
  resumo: 'Ask the question in your own words ("average ticket by channel in Curitiba last month") and the chart appears, no SQL needed.',
  descricao: 'As you type, Jev selects four things in one call: metric, breakdown, region, and period, always from columns that exist. The code sums the data and draws the chart; when a question asks for a metric the dashboard does not have, it says so instead of making one up.',
  marcas: ['immediate', 'closed list'],
  motor: 'aovivo',
  tema: { acento: '#06b6d4', acento2: '#a78bfa' },
  origem: 'community: interfaces that select components as you type (Workday, about 300 ms in production)',

  contexto: {
    empresa: 'Torra Boa — an online specialty coffee shop serving all of Brazil',
    hoje: 'Tuesday, October 20, 2026 (the latest closed month is September)',
    dados_do_painel: 'revenue, orders, average order value, and new customers from January through September 2026, by month, region, product, and channel',
  },

  aovivo: {
    skin: 'painel',
    janela: 'Torra Boa · sales dashboard',
    rotulo: 'Question',
    placeholder: 'Ask in your own words: “How much did we sell by region last quarter?”',
    dica: 'Jev selects the filters; the code sums and charts the data.',
    debounce: 220,
    velocidade: 1.25,
    pausa: 3400,
  },

  decisoes: [
    {
      id: 'metrica', tipo: 'choice', papel: 'barras', limite: 3, titulo: 'Metric',
      pergunta: 'Which number does the person want to see? Rules: value in reais → revenue; number of orders or purchases → orders; average value per order → average order value; first-time buyers → new customers; a metric the dashboard does not have (profit, margin, cost, inventory, returns, reviews) → unavailable metric.',
      opcoes: OPCOES.metrica,
    },
    {
      id: 'quebra', tipo: 'choice', papel: 'barras', limite: 3, titulo: 'Breakdown',
      pergunta: 'How should the chart group the numbers? Rules: month-to-month changes or trends → by month; compare regions or states → by region; compare products → by product; compare sales channels → by channel. If no grouping is requested, use by month.',
      opcoes: OPCOES.quebra,
    },
    {
      id: 'regiao', tipo: 'choice', papel: 'barras', limite: 3, titulo: 'Region',
      pergunta: 'Does the question filter to a region of Brazil? Map a state or city to its region (for example, Salvador or Recife → Northeast; Curitiba or Porto Alegre → South; Goiânia or Brasília → Central-West; Manaus or Belém → North; São Paulo, Rio, or Belo Horizonte → Southeast). If no region is filtered, or the question compares regions, choose all Brazil.',
      opcoes: OPCOES.regiao,
    },
    {
      id: 'periodo', tipo: 'choice', papel: 'barras', limite: 3, titulo: 'Period',
      pergunta: 'Which period does the question ask for? Today is October 20, 2026, and September is the latest closed month. Rules: last month or September → last month; quarter, last three months, or last 90 days → quarter; this year, 2026, since January, or no period specified → year.',
      opcoes: OPCOES.periodo,
    },
  ],

  render(r) {
    const R = r.respostas || {};
    const ids = ['metrica', 'quebra', 'regiao', 'periodo'];
    if (!ids.every((k) => R[k])) return '';
    const esc1 = (k) => R[k].choice;
    const conf = (k) => (R[k].probabilities || {})[R[k].choice] ?? 0;
    const op = (k) => OPCOES[k].find((o) => o.id === esc1(k)) || { rotulo: esc1(k), icone: '•' };
    const semDado = R.metrica.choice === 'nao_tem';
    const chips = (semDado ? ['metrica'] : ids).map((k) => {
      const c = conf(k), o = op(k);
      const txt = k === 'periodo' ? `${o.rotulo} · ${ROTULO_PERIODO[o.id] || ''}` : o.rotulo;
      return `<span class="mj-chip ${c < 0.6 ? 'medio' : 'acento'}" title="${esc(o.desc)}">${o.icone} ${esc(txt)} <span style="opacity:.7;font-family:var(--mj-mono)">${Math.round(c * 100)}%</span></span>`;
    }).join('');
    const duvida = (semDado ? [] : ids).filter((k) => conf(k) < 0.6).map((k) => ({ metrica: 'metric', quebra: 'breakdown', regiao: 'region', periodo: 'period' }[k]));
    const cab = `<div style="display:flex;gap:6px;flex-wrap:wrap;margin-bottom:12px">${chips}</div>`;
    if (semDado) {
      return `<div class="mj-widget mj-painel-box" style="padding:16px">${cab}<div style="display:flex;gap:14px;align-items:flex-start;padding:14px;border-radius:12px;background:color-mix(in srgb,var(--mj-medio) 10%,transparent);border:1px solid color-mix(in srgb,var(--mj-medio) 40%,transparent)"><span style="font-size:30px">🙅</span><div><b style="font-size:16px">This metric is not in the dashboard.</b><div style="font-size:13.5px;color:var(--mj-mudo);margin-top:4px">Instead of making up a number, the dashboard says so. Available metrics: revenue, orders, average order value, and new customers, by month, region, product, or channel.</div></div></div></div>`;
    }
    const metrica = esc1('metrica'), quebra = esc1('quebra'), regiao = esc1('regiao'), periodo = esc1('periodo');
    const { itens, total } = agregar(metrica, quebra, regiao, periodo);
    if (!itens.length) return '';
    const titulo = `${op('metrica').rotulo} ${op('quebra').rotulo}`;
    const onde = regiao === 'todas' ? 'All Brazil' : REGIOES[regiao];
    const grafico = quebra === 'por_mes' ? colunas(itens, metrica) : barras(itens, metrica, total);
    const rotTotal = metrica === 'ticket_medio' ? 'average order value for the period' : 'total for the period';
    return `<div class="mj-widget mj-painel-box" style="padding:16px">${cab}
      <div style="display:flex;align-items:flex-end;gap:12px;flex-wrap:wrap;margin-bottom:10px">
        <div style="min-width:0;flex:1"><div style="font:750 18px/1.25 var(--mj-f)">${esc(titulo)}</div><div style="font-size:12.5px;color:var(--mj-mudo)">${esc(onde)} · ${ROTULO_PERIODO[periodo]} · ${UNIDADE[metrica]}</div></div>
        <div style="text-align:right"><div style="font:800 24px/1.1 var(--mj-mono);color:var(--mj-acento)">${longo(metrica, total)}</div><div style="font-size:11.5px;color:var(--mj-dim)">${rotTotal}</div></div>
      </div>
      <div style="animation:mj-entra .4s var(--mj-ease)">${grafico}</div>
      <div style="margin-top:8px;font-size:12px;color:var(--mj-dim)">${duvida.length ? `🤔 Jev is unsure about ${duvida.join(' and ')}: check the highlighted filter. ` : ''}No SQL is generated: the code only filters and sums the selected columns.</div>
    </div>`;
  },

  exemplos: [
    { titulo: 'By region', texto: 'quanto vendemos por região no último trimestre?', esperado: { metrica: 'faturamento', quebra: 'por_regiao', regiao: 'todas', periodo: 'trimestre' } },
    { titulo: 'Northeast', texto: 'pedidos do Nordeste mês a mês este ano', esperado: { metrica: 'pedidos', quebra: 'por_mes', regiao: 'nordeste', periodo: 'ano' } },
    { titulo: 'Average order value by channel', texto: 'ticket médio por canal em Curitiba e Porto Alegre, mês passado', esperado: { metrica: 'ticket_medio', quebra: 'por_canal', regiao: 'sul', periodo: 'ultimo_mes' } },
    { titulo: 'New customers', texto: 'quais produtos trouxeram mais clientes novos no Sudeste nos últimos 3 meses?', esperado: { metrica: 'clientes_novos', quebra: 'por_produto', regiao: 'sudeste', periodo: 'trimestre' } },
    { titulo: 'Profit', texto: 'qual foi o nosso lucro em setembro?', esperado: { metrica: 'nao_tem', periodo: 'ultimo_mes' } },
  ],
};
