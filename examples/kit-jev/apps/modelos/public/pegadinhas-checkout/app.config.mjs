// Checkout Trap Detector — the extension reads a checkout page and Jev flags, line by line, what it charges beyond the displayed price.
// To adapt: replace PEGADINHAS with the patterns you want to detect and add your store pages as examples.
const PEGADINHAS = [
  { id: 'taxa_escondida', rotulo: 'Hidden fee', icone: '🧾', cor: '#f87171', desc: 'fee shown only at checkout or with a vague name, such as “convenience fee,” “service fee,” or “processing fee”' },
  { id: 'contagem_falsa', rotulo: 'Manufactured urgency', icone: '⏰', cor: '#fbbf24', desc: 'time or inventory pressure, such as “offer ends in 04:59,” “only 2 left,” or “128 people viewing now”' },
  { id: 'item_pre_marcado', rotulo: 'Preselected item', icone: '☑️', cor: '#fb923c', desc: 'a checked box (☑) adds a product, warranty, insurance, or one-time donation you did not request' },
  { id: 'assinatura_disfarcada', rotulo: 'Disguised subscription', icone: '🔁', cor: '#f43f5e', desc: 'a recurring monthly or yearly charge disguised as a free trial, club, or benefit; it counts even if the box is already checked' },
  { id: 'preco_isca', rotulo: 'Bait-and-switch price', icone: '🎣', cor: '#e879f9', desc: 'the charged price is higher than advertised (“starting at,” an expired promotion, or a sold-out tier)' },
  { id: 'frete_surpresa', rotulo: 'Surprise shipping', icone: '🚚', cor: '#a78bfa', desc: 'shipping appears only at the end or costs more than advertised (“free shipping” becomes a charge)' },
  { id: 'nenhuma', rotulo: 'No trap', icone: '✓', cor: '#34d399', tom: 'bom', desc: 'normal line: store name, clearly priced product, unchecked box (☐), subtotal, total, delivery time, payment method, or button' },
];
const POR_ID = Object.fromEntries(PEGADINHAS.map((p) => [p.id, p]));
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
// Code-calculated amounts (Jev only flags the line): its “R$ x” value, monthly “R$ x/month” charges, and totals, which are never added again.
const num = (s) => parseFloat(s.replace(/\./g, '').replace(',', '.'));
const valorDe = (t) => { const m = /R\$\s?([\d.]+,\d{2})/.exec(t); return m ? num(m[1]) : 0; };
const recorrenteDe = (t) => { const m = /R\$\s?([\d.]+,\d{2})\s*(?:\/|por\s+)(mês|ano)/i.exec(t); return m ? { valor: num(m[1]), por: m[2].toLowerCase() } : null; };
const ehTotal = (t) => /^\s*(sub)?total\b/i.test(t);
const brl = (v) => 'R$ ' + v.toFixed(2).replace('.', ',').replace(/\B(?=(\d{3})+(?!\d))/g, '.');

export default {
  id: 'pegadinhas-checkout',
  titulo: 'Checkout Trap Detector',
  emoji: '🕵️',
  categoria: 'confianca',
  ordem: 22,
  resumo: 'Before you click "Pay", Jev reads the page line by line and flags the hidden fee, the disguised subscription and the manufactured urgency.',
  descricao: 'A browser extension sends checkout page text to Jev, which labels each line and gives an overall verdict in one pass. Code, not Jev, calculates the cost of the traps. A keyword filter would miss cases like “free shipping” in the ad followed by a shipping charge at checkout.',
  marcas: ['instant', 'closed set'],
  motor: 'aovivo',
  tema: { acento: '#ec4899', acento2: '#f59e0b' },
  origem: 'Unattributed idea from the awesome-jev list (“price traps”).',

  contexto: {
    quem_usa: 'browser extension for online shoppers; it reads the checkout page before they click “Pay”',
    objetivo: 'show every charge beyond the advertised price so the shopper can decide without pressure',
  },

  aovivo: {
    skin: 'checkout',
    janela: 'Checkout page · text read by the extension',
    rotulo: 'Checkout page',
    placeholder: 'Paste checkout page text here (one item per line)…',
    dica: 'Each line becomes a question. ☑ = checked box; ☐ = unchecked box.',
    digitar: false,
    pausa: 7000,
    rotuloLinha: 'Page line',
    campo: 'pagina',
  },

  decisoes: [
    {
      id: 'veredito', tipo: 'choice', papel: 'destaque', titulo: 'Verdict',
      pergunta: 'Does the checkout page contain any of these traps: (1) a hidden or vaguely named fee; (2) a countdown or inventory pressure; (3) a prechecked box that adds an item, insurance, or donation; (4) a disguised recurring charge; (5) a price above the advertised price; or (6) shipping shown only at the end? If none: trustworthy. Only time pressure or a low-cost, easy-to-uncheck item: caution. Hidden fee, disguised subscription, higher price, or surprise shipping: avoid.',
      opcoes: [
        { id: 'confiavel', rotulo: 'Trustworthy', icone: '✅', cor: '#34d399', desc: 'clear pricing and no traps: you pay what you saw' },
        { id: 'atencao', rotulo: 'Caution', icone: '✋', cor: '#fbbf24', desc: 'only time pressure or a small preselected item: you can buy after unchecking it and taking your time' },
        { id: 'evite', rotulo: 'Avoid', icone: '⛔', cor: '#f87171', desc: 'charges more than shown: hidden fee, disguised subscription, higher price, or surprise shipping' },
      ],
    },
    {
      id: 'recorrente', tipo: 'noul', papel: 'alerta', titulo: 'Recurring charge', rotulo: 'recurring charge', icone: '🔁', tom: 'ruim', limiar: 0.5,
      mensagem: 'This purchase starts a recurring charge', mensagemOk: 'No hidden recurring charges on this page.',
      pergunta: 'If the shopper pays as shown, leaving checked boxes ☑ unchanged, will they start a recurring monthly or yearly charge, even if it begins after a free trial?',
    },
    {
      // The "screen" role suppresses the default list; the render function below draws the checkout with flagged lines.
      id: 'pegadinha', tipo: 'choice', porLinha: true, papel: 'tela', titulo: 'Trap (per line)',
      pergunta: 'Which trap appears on this checkout line? Judge only the selected line, using the full page (field pagina) as context. A recurring charge is a disguised subscription, even when prechecked; a checked one-time charge is a preselected item.',
      opcoes: PEGADINHAS.map(({ id, rotulo, icone, desc, tom }) => ({ id, rotulo, icone, desc, tom: tom || 'ruim' })),
    },
  ],

  // Render the checkout as the shopper sees it, with Jev's flagged lines; code calculates the total amount.
  render(r) {
    const linhas = r.linhas || [];
    let unico = 0, mensal = 0, anual = 0, n = 0;
    const rows = linhas.map((l, i) => {
      const a = l.respostas && l.respostas.pegadinha;
      const p = a && POR_ID[a.choice];
      const ruim = p && p.id !== 'nenhuma';
      if (ruim) {
        n++;
        const rec = recorrenteDe(l.texto);
        if (ehTotal(l.texto)) { /* A total is not a new charge. */ }
        else if (p.id === 'assinatura_disfarcada' && rec) { if (rec.por === 'ano') anual += rec.valor; else mensal += rec.valor; }
        else if (['taxa_escondida', 'item_pre_marcado', 'frete_surpresa'].includes(p.id)) unico += valorDe(l.texto);
      }
      const conf = a ? Math.round((a.probabilities?.[a.choice] ?? 0) * 100) : 0;
      const estilo = ruim ? `border-left:3px solid ${p.cor};background:color-mix(in srgb, ${p.cor} 11%, transparent)` : 'border-left:3px solid transparent';
      const etiqueta = ruim ? `<span class="mj-chip" style="color:${p.cor};border-color:${p.cor}">${p.icone} ${esc(p.rotulo)} · ${conf}%</span>` : '';
      return `<div style="display:flex;justify-content:space-between;align-items:center;gap:10px;padding:6px 10px;border-radius:8px;${estilo}${i === 0 ? ';font-weight:700' : ''}"><span style="min-width:0;overflow-wrap:anywhere">${esc(l.texto)}</span>${etiqueta}</div>`;
    }).join('');
    const custo = unico || mensal || anual
      ? `💸 Traps with a price on this page: <b>${brl(unico)}</b>${mensal ? ` now + <b>${brl(mensal)}/month</b>` : ''}${anual ? ` + <b>${brl(anual)}/year</b>` : ''} <span class="dim">(added by code)</span>`
      : (n ? 'These traps have no direct price: they rely on urgency or a changed price.' : '✅ Nothing beyond what you saw.');
    return `<div class="mj-widget mj-painel-box"><h4>Checkout review <span class="tp">${n} trap${n === 1 ? '' : 's'} across ${linhas.length} lines</span></h4><div style="display:grid;gap:3px;font-size:13.5px">${rows}</div><p style="margin:10px 0 0;font-size:13px">${custo}</p></div>`;
  },

  exemplos: [
    {
      titulo: 'Sneakers with everything included',
      texto: 'Vitrine Fácil · Finalizar compra\n⏰ Oferta relâmpago: termina em 04:59\nTênis Corrida Leve Pro, tamanho 40 — R$ 189,90\n🔥 Só restam 2 unidades no seu tamanho\n☑ Garantia estendida de 12 meses — R$ 29,90\n☑ Clube Vitrine+: 30 dias grátis, depois R$ 29,90/mês\nFrete expresso: R$ 34,90 (o anúncio dizia “frete grátis”)\nTaxa de conveniência: R$ 9,90\nTotal: R$ 264,60\nPagar agora',
      esperado: { veredito: 'evite', recorrente: true },
      esperadoLinhas: [
        { pegadinha: 'nenhuma' }, { pegadinha: 'contagem_falsa' }, { pegadinha: 'nenhuma' }, { pegadinha: 'contagem_falsa' }, { pegadinha: 'item_pre_marcado' },
        { pegadinha: 'assinatura_disfarcada' }, { pegadinha: 'frete_surpresa' }, { pegadinha: 'taxa_escondida' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' },
      ],
    },
    {
      titulo: 'Online grocery',
      texto: 'Mercado Bom Preço · Seu carrinho\nArroz integral 5 kg — R$ 27,90\nCafé torrado 500 g — R$ 18,49\nAzeite extra virgem 500 ml — R$ 39,90\n⏳ Preços garantidos por mais 09:59\n☑ Arredondar e doar R$ 0,71 ao Projeto Mata Viva\n☐ Sacola retornável (+ R$ 3,50)\nEntrega agendada amanhã, 8h–12h: R$ 9,90 (o mesmo valor mostrado no carrinho)\nTotal: R$ 96,90\nPagar com Pix ou cartão',
      esperado: { veredito: 'atencao', recorrente: false },
      esperadoLinhas: [
        { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'contagem_falsa' },
        { pegadinha: 'item_pre_marcado' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' },
      ],
    },
    {
      titulo: 'Honest bookstore',
      texto: 'Livraria Sereno · Pagamento\nA Casa das Marés (capa comum) — R$ 59,90\n☐ Embrulho para presente (+ R$ 5,00)\nFrete PAC: R$ 12,40 (o mesmo calculado no carrinho)\nPrazo: 5 a 7 dias úteis\nTotal: R$ 72,30\nParcele em até 3x sem juros no cartão\nSem taxas extras: você paga exatamente o total acima.\nConfirmar pedido',
      esperado: { veredito: 'confiavel', recorrente: false },
      esperadoLinhas: [
        { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' },
        { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' },
      ],
    },
    {
      titulo: 'Ingresso de show',
      texto: 'Palco Certo · Checkout\nFestival Sons do Cerrado · Pista · anunciado “a partir de R$ 80”\nIngresso Pista (1º lote esgotado): R$ 160,00\nTaxa de serviço: R$ 32,00\nTaxa de processamento: R$ 7,50\n👀 128 pessoas estão vendo este evento agora\n☑ Palco Certo Prime: entrada antecipada, 7 dias grátis e depois R$ 19,90/mês\nTotal hoje: R$ 199,50\nFinalizar',
      esperado: { veredito: 'evite', recorrente: true },
      esperadoLinhas: [
        { pegadinha: 'nenhuma' }, null, { pegadinha: 'preco_isca' }, { pegadinha: 'taxa_escondida' }, { pegadinha: 'taxa_escondida' },
        { pegadinha: 'contagem_falsa' }, { pegadinha: 'assinatura_disfarcada' }, { pegadinha: 'nenhuma' }, { pegadinha: 'nenhuma' },
      ],
    },
  ],
};
