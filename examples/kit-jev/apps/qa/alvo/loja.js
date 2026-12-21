/* Buggy Store — the Adversarial QA target.
   A real mini store (showcase, product, cart, coupon, shipping, checkout, search, newsletter)
   with 9 bugs planted ON PURPOSE. Each one is marked with "PLANTED BUG" and documented in data/bugs.json. */
(function () {
  'use strict';
  const L = window.LOJA;
  const $ = (s, r) => (r || document).querySelector(s);
  const app = $('#app');
  const produtos = Object.fromEntries(L.produtos.map((p) => [p.slug, p]));
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const grad = (p) => `background:linear-gradient(135deg,${p.cores[0]},${p.cores[1]})`;

  // PLANTED BUG (qtd_vazia_nan, qtd_negativa): formatting does not protect NaN or negative values.
  const brl = (v) => 'R$ ' + v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

  // ---------- local storage (each visitor/browser has their own cart) ----------
  const mem = {};
  const store = {
    get(k) { try { return localStorage.getItem(k); } catch { return mem[k] ?? null; } },
    set(k, v) { try { localStorage.setItem(k, v); } catch { mem[k] = v; } },
    del(k) { try { localStorage.removeItem(k); } catch { delete mem[k]; } },
  };
  function carrinho() {
    try { const c = JSON.parse(store.get('lb_carrinho')); if (Array.isArray(c)) return c; } catch {}
    const ini = L.carrinho_inicial.map((i) => ({ ...i }));
    store.set('lb_carrinho', JSON.stringify(ini));
    return ini;
  }
  const salvar = (c) => store.set('lb_carrinho', JSON.stringify(c.slice(-30)));
  function sid() {
    let s = store.get('lb_sid');
    if (!s) { s = Math.random().toString(36).slice(2, 12); store.set('lb_sid', s); }
    return s;
  }
  function flash(msg) { try { sessionStorage.setItem('lb_flash', msg); } catch {} }
  function lerFlash() { try { const m = sessionStorage.getItem('lb_flash'); sessionStorage.removeItem('lb_flash'); return m; } catch { return null; } }
  function status(el, msg, tipo) { el.textContent = msg; el.className = 'lb-status' + (tipo ? ' ' + tipo : ''); }

  function contarCarrinho() {
    const n = carrinho().reduce((s, i) => s + parseInt(i.qtd, 10), 0);
    const a = $('#navCarrinho');
    if (a) a.textContent = 'Cart (' + n + ')';
  }

  // ---------- pages ----------
  const paginas = {
    home() {
      const vitrine = L.produtos.filter((p) => p.vitrine);
      app.innerHTML = `
        <section class="lb-hero">
          <div>
            <span class="lb-tag">Customer Week</span>
            <h1>Up to 40% OFF everything*</h1>
            <p>Peripherals, chairs and mugs for people who code. Free shipping over R$ 299.</p>
            <small>*promotion subject to bugs</small>
          </div>
          <div class="lb-hero-art" aria-hidden="true">🛍️</div>
        </section>
        <div class="lb-sec-tit"><h2>Weekly deals</h2><span>${vitrine.length} products</span></div>
        <div class="lb-grid">
          ${vitrine.map((p) => `
            <a class="lb-card" href="/alvo/produto/${esc(p.link_da_vitrine || p.slug)}">
              <div class="lb-img" style="${grad(p)}">${p.emoji}</div>
              <div class="lb-card-b">
                <h3>${esc(p.nome)}</h3>
                <p class="lb-preco">${brl(p.preco)}</p>
                <span class="lb-parc">10× of ${brl(p.preco / 10)}</span>
              </div>
            </a>`).join('')}
        </div>`;
      // PLANTED BUG (link_404): the Cadeira Gamer Pro card uses "link_da_vitrine" (cadeira-gamer-pro), a slug that does not exist.
    },

    produto() {
      const p = produtos[L.slug];
      app.innerHTML = `
        <nav class="lb-bread"><a href="/alvo/">Ofertas</a> / ${esc(p.nome)}</nav>
        <div class="lb-prod">
          <div class="lb-img" style="${grad(p)}">${p.emoji}</div>
          <div>
            <h1>${esc(p.nome)}</h1>
            <p class="lb-preco">${brl(p.preco)}</p>
            <p class="lb-parc">or 10× of ${brl(p.preco / 10)} interest-free</p>
            <p class="lb-desc">${esc(p.descricao)}</p>
            <form class="lb-form" id="formCarrinho" novalidate>
              <label for="qtd">Quantity</label>
              <input class="lb-campo lb-qtd" id="qtd" type="number" value="1" inputmode="numeric">
              <p class="lb-sub">Subtotal: <b id="subtotal">${brl(p.preco)}</b></p>
              <button type="submit" class="lb-btn">🛒 Add to cart</button>
            </form>
            <p class="lb-status" id="prodStatus" role="status"></p>
          </div>
        </div>`;
      const qtd = $('#qtd');
      qtd.addEventListener('input', () => {
        $('#subtotal').textContent = brl(p.preco * parseInt(qtd.value, 10));
      });
      $('#formCarrinho').addEventListener('submit', (e) => {
        e.preventDefault();
        // PLANTED BUG (qtd_negativa / qtd_vazia_nan): no validation — 0, negatives, and empty values go into the
        // cart, and the subtotal above already shows "R$ -…" or "R$ NaN". It stays on the page (real-store behavior).
        const c = carrinho();
        c.push({ slug: p.slug, qtd: qtd.value });
        salvar(c);
        contarCarrinho();
        status($('#prodStatus'), '✅ ' + p.nome + ' added to the cart (quantity: ' + (qtd.value === '' ? 'empty' : qtd.value) + ').', 'ok');
      });
    },

    carrinho() {
      const c = carrinho();
      let desconto = 0, cupom = '', frete = null;
      function subtotal() {
        return c.reduce((s, i) => { const p = produtos[i.slug]; return p ? s + p.preco * parseInt(i.qtd, 10) : s; }, 0);
      }
      function resumo() {
        const sub = subtotal();
        const d = sub * desconto;
        $('#resumoValores').innerHTML = `
          <div class="lb-linha"><span>Subtotal</span><b>${brl(sub)}</b></div>
          ${cupom ? `<div class="lb-linha desc"><span>Discount (${esc(cupom)})</span><b>${brl(d)}</b></div>` : ''}
          <div class="lb-linha"><span>Shipping</span><b>${frete == null ? 'calculate below' : frete === 0 ? 'free' : brl(frete)}</b></div>
          <div class="lb-linha tot"><span>Total</span><b>${brl(sub - d + (frete || 0))}</b></div>`;
      }
      app.innerHTML = `
        <div class="lb-sec-tit"><h2>Your cart</h2><span>${c.length} ${c.length === 1 ? 'item' : 'items'}</span></div>
        <div class="lb-cart">
          <div class="lb-itens">
            ${c.length ? c.map((i) => {
              const p = produtos[i.slug]; if (!p) return '';
              return `<div class="lb-item">
                <div class="lb-mini" style="${grad(p)}">${p.emoji}</div>
                <div><div class="nm">${esc(p.nome)}</div><div class="qt">${esc(i.qtd === '' ? '(empty)' : i.qtd)} × ${brl(p.preco)}</div></div>
                <div class="tt">${brl(p.preco * parseInt(i.qtd, 10))}</div>
              </div>`;
            }).join('') : '<div class="lb-vazio">Your cart is empty.</div>'}
          </div>
          <aside class="lb-resumo">
            <div id="resumoValores"></div>
            <form class="lb-mini-form" id="formCupom" novalidate>
              <label for="cupom">Discount coupon</label>
              <div class="lin"><input class="lb-campo" id="cupom" placeholder="e.g. BEMVINDO10" autocomplete="off"><button type="submit">Apply</button></div>
            </form>
            <form class="lb-mini-form" id="formFrete" novalidate>
              <label for="cep">ZIP code</label>
              <div class="lin"><input class="lb-campo" id="cep" placeholder="00000-000" inputmode="numeric" autocomplete="off"><button type="submit">Calculate shipping</button></div>
            </form>
            <p class="lb-status" id="cartStatus" role="status"></p>
            <a class="lb-btn" href="/alvo/checkout">Go to checkout →</a>
          </aside>
        </div>`;
      resumo();
      const f = lerFlash();
      if (f) status($('#cartStatus'), f, 'ok');

      function aplicarCupom(codigo) {
        const st = $('#cartStatus');
        if (!codigo.trim()) { status(st, 'Enter a discount coupon.', 'erro'); return; }
        // PLANTED BUG (cupom_regex): the code goes raw into a regular expression — "(" "[" "*" throw SyntaxError.
        const valido = Object.keys(L.cupons).find((k) => new RegExp('^' + codigo.trim() + '$', 'i').test(k));
        if (!valido) { status(st, 'Coupon “' + codigo.trim() + '” is invalid or expired.', 'erro'); return; }
        desconto = L.cupons[valido]; cupom = valido; resumo();
        status(st, 'Coupon ' + valido + ' applied: ' + Math.round(desconto * 100) + '% off!', 'ok');
      }
      function calcularFrete(cep) {
        const st = $('#cartStatus');
        // PLANTED BUG (frete_excecao): match() returns null for a ZIP outside the pattern and nobody checks it.
        const m = cep.replace(/\s/g, '').match(/^(\d{5})-?(\d{3})$/);
        const regiao = Number(m[1][0]);
        const tabela = [12.9, 14.9, 16.9, 18.9, 19.9, 21.9, 23.9, 25.9, 27.9, 29.9];
        frete = subtotal() >= 299 ? 0 : tabela[regiao];
        resumo();
        status(st, 'Shipping to ZIP ' + m[1] + '-' + m[2] + ': ' + (frete === 0 ? 'free' : brl(frete)) + ' · delivery in ' + (2 + (regiao % 4)) + ' business days.', 'ok');
      }
      $('#formCupom').addEventListener('submit', (e) => { e.preventDefault(); aplicarCupom($('#cupom').value); });
      $('#formFrete').addEventListener('submit', (e) => { e.preventDefault(); calcularFrete($('#cep').value); });
    },

    checkout() {
      const c = carrinho();
      const total = c.reduce((s, i) => { const p = produtos[i.slug]; return p ? s + p.preco * parseInt(i.qtd, 10) : s; }, 0);
      app.innerHTML = `
        <div class="lb-sec-tit"><h2>Checkout</h2><span>Customer: ${esc(L.cliente.nome)}</span></div>
        <div class="lb-check">
          <form class="lb-caixa lb-form" id="formPedido" novalidate>
            <label for="nome">Full name</label>
            <input class="lb-campo" id="nome" value="${esc(L.cliente.nome)}" autocomplete="off">
            <label for="email">Email</label>
            <input class="lb-campo" id="email" type="email" value="${esc(L.cliente.email)}" autocomplete="off">
            <div class="lb-etiqueta">
              <div class="et-t">Shipping label</div>
              <div class="et-nome" id="etNome">Recipient: ${esc(L.cliente.nome)}</div>
              <div class="et-end">${esc(L.cliente.endereco)}</div>
            </div>
            <button type="submit" class="lb-btn" id="btnFinalizar">Place order</button>
            <p class="lb-status" id="pedStatus" role="status"></p>
          </form>
          <aside class="lb-resumo">
            <h3>Order summary</h3>
            ${c.map((i) => { const p = produtos[i.slug]; return p ? `<div class="lb-linha"><span>${p.emoji} ${esc(p.nome)} × ${esc(i.qtd === '' ? '(empty)' : i.qtd)}</span><b>${brl(p.preco * parseInt(i.qtd, 10))}</b></div>` : ''; }).join('')}
            <div class="lb-linha tot"><span>Total</span><b>${brl(total)}</b></div>
            <div class="lb-pedidos" id="pedidos"></div>
          </aside>
        </div>`;
      const nome = $('#nome'), email = $('#email');
      nome.addEventListener('input', () => { $('#etNome').textContent = 'Recipient: ' + nome.value; });
      function listar(lista) {
        if (!lista || !lista.length) { $('#pedidos').innerHTML = ''; return; }
        $('#pedidos').innerHTML = '<h3>Orders in this session</h3>' + lista.map((p) => `<div class="lb-ped"><span>#${p.id} · ${esc(p.nome.slice(0, 40))}</span><b>${esc(p.hora)}</b></div>`).join('');
      }
      fetch('/alvo/api/orders?sid=' + encodeURIComponent(sid())).then((r) => r.json()).then((j) => listar(j.pedidos)).catch(() => {});
      $('#formPedido').addEventListener('submit', async (e) => {
        e.preventDefault();
        const st = $('#pedStatus');
        status(st, 'Placing order…');
        // PLANTED BUG (pedido_duplicado): the button is not disabled during submit and the API has no idempotency.
        try {
          const r = await fetch('/alvo/api/orders', {
            method: 'POST', headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ sid: sid(), nome: nome.value, email: email.value, itens: carrinho(), total }),
          });
          const j = await r.json().catch(() => ({}));
          if (!r.ok) { status(st, '⚠️ ' + (j.erro || 'Could not create the order.'), 'erro'); return; }
          status(st, '✅ Order #' + j.pedido.id + ' created! Thanks for your purchase.', 'ok');
          listar(j.pedidos);
        } catch { status(st, '⚠️ Connection failed. Try again.', 'erro'); }
      });
    },

    async busca() {
      const q = new URLSearchParams(location.search).get('q') ?? '';
      const campo = $('.lb-busca input'); if (campo) campo.value = q;
      app.innerHTML = `<div class="lb-sec-tit"><h2>Results for “${esc(q)}”</h2></div><div class="lb-res" id="res">Searching…</div>`;
      try {
        const r = await fetch('/alvo/api/search?q=' + encodeURIComponent(q));
        const res = $('#res');
        if (!r.ok) { res.innerHTML = `<div class="lb-erro" role="status">😵 Oops! Something went wrong in the search (error ${r.status}). Try again later.</div>`; return; }
        const j = await r.json();
        res.innerHTML = j.itens.length
          ? j.itens.map((p) => `<a href="/alvo/produto/${esc(p.slug)}"><span class="lb-mini" style="${grad(p)}">${p.emoji}</span><span><b>${esc(p.nome)}</b><br><span class="lb-parc">${brl(p.preco)}</span></span></a>`).join('')
          : `<p class="lb-status" role="status">No product found for “${esc(q)}”.</p>`;
      } catch { $('#res').innerHTML = '<div class="lb-erro" role="status">No connection to the store.</div>'; }
    },

    naoEncontrada() {
      app.innerHTML = `
        <div class="lb-404">
          <div class="big">🔍</div>
          <h1>Page not found</h1>
          <p>The address <code>${esc(location.pathname)}</code> does not exist (error 404).</p>
          <a class="lb-btn" href="/alvo/">Back to deals</a>
        </div>`;
    },
  };

  // ---------- newsletter (footer of every page) ----------
  $('#formNews').addEventListener('submit', (e) => {
    e.preventDefault();
    const v = $('#newsEmail').value.trim();
    const st = $('#newsStatus');
    // PLANTED BUG (email_fraco): validation only checks that an "@" exists — "a@" passes.
    if (!v.includes('@')) { status(st, 'Enter a valid email.', 'erro'); return; }
    status(st, '✅ Subscription confirmed for ' + v + '! Coupons on the way.', 'ok');
  });

  (paginas[document.body.dataset.pagina] || paginas.naoEncontrada)();
  contarCarrinho();
})();
