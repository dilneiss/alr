// "Models to adapt" section of the hub: reads /m/catalogo.json (models server) and builds the cards with the kit
// catalogue number, with category filter and search. Each card opens the app (/m/<id>/).
(function () {
  const CAT = {
    'ao-vivo': 'Live', imediata: 'Instant AI', atendimento: 'Support', confianca: 'Trust and safety', vendas: 'Sales and creators',
    dados: 'Data and back office', construtores: 'For people building with AI', voz: 'Voice and real time', educacao: 'Education',
    radares: 'Radars and alerts', juridico: 'Legal and public sector', 'casa-jogos': 'Home and games',
  };
  const MOTOR = { fluxo: 'a queue that organizes itself', aovivo: 'reacts as you type', conversa: 'live conversation', agente: 'an agent that asks permission', pares: 'compares peers', provas: 'proof of trust', laboratorio: 'laboratory', palco: 'live: voice, camera or game' };
  const ENTRADA = { voz: '🎙️ talk to it', camera: '📷 uses your camera', jogo: '🎮 play' };
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const sec = document.getElementById('modelos');
  const grade = document.getElementById('mod-grade');
  const filtros = document.getElementById('mod-filtros');
  const busca = document.getElementById('mod-busca');
  const contagem = document.getElementById('mod-n');
  if (!sec || !grade) return;
  let apps = [], cat = 'todas';

  function base() { return document.querySelectorAll('#grid .plate').length || 17; }

  function render() {
    const q = (busca.value || '').trim().toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '');
    const vis = apps.filter((a) => (cat === 'todas' || a.categoria === cat) && (!q || a._busca.includes(q)));
    contagem.textContent = vis.length === apps.length ? `${apps.length} models` : `${vis.length} of ${apps.length} models`;
    grade.innerHTML = vis.map((a) => `
      <article class="mod" style="--ac:${esc(a.acento || '#B23A22')}" id="modelo-${esc(a.id)}">
        <a class="mod-a" href="/m/${esc(a.id)}/" target="_blank" rel="noopener" aria-label="Open ${esc(a.titulo)}">
          <span class="mod-shot"><img src="/m/_shots/${esc(a.id)}.jpg" alt="" loading="lazy" decoding="async" width="720" height="450" onerror="this.parentNode.remove()"></span>
          <span class="mod-top"><span class="mod-n">${String(a.n).padStart(2, '0')}${a.motor === 'palco' ? '<b class="mod-vivo">live</b>' : ''}</span><span class="mod-e" aria-hidden="true">${esc(a.emoji)}</span></span>
          <h3>${esc(a.titulo)}</h3>
          <p>${esc(a.resumo)}</p>
          <span class="mod-meta"><span>${esc(CAT[a.categoria] || a.categoria)}</span><span>${esc((a.entrada && ENTRADA[a.entrada]) || MOTOR[a.motor] || a.motor)}</span></span>
          <span class="mod-tags">${(a.marcas || []).map((m) => `<span>${esc(m)}</span>`).join('')}</span>
        </a>
        <div class="mod-acts">
          <a class="btn btn--ink" href="/m/${esc(a.id)}/?auto" target="_blank" rel="noopener">See it working</a>
        </div>
      </article>`).join('') || '<p class="mod-vazio">No model matches this filter.</p>';
  }

  async function carregar() {
    let r;
    try { r = await (await fetch('/m/catalogo.json', { cache: 'no-store' })).json(); } catch { grade.innerHTML = '<p class="mod-vazio">Could not load the models right now.</p>'; return; }
    const b = base();
    apps = (r.apps || []).map((a, i) => ({ ...a, n: a.n || b + i + 1, _busca: [a.titulo, a.resumo, a.descricao, CAT[a.categoria], (a.marcas || []).join(' ')].join(' ').toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '') }));
    const usadas = Object.keys(CAT).filter((k) => apps.some((a) => a.categoria === k));
    filtros.innerHTML = ['todas', ...usadas].map((k) => `<button type="button" class="mod-f${k === cat ? ' on' : ''}" data-cat="${k}">${k === 'todas' ? 'All' : esc(CAT[k])} <b>${k === 'todas' ? apps.length : apps.filter((a) => a.categoria === k).length}</b></button>`).join('');
    const total = b + apps.length;
    for (const id of ['n-apps', 'n-apps-h']) { const n = document.getElementById(id); if (n) { n.textContent = String(total); n.dataset.digitos = String(total).length; } }
    const rg = document.getElementById('mod-range'); if (rg && apps.length) rg.textContent = `${apps.length} models`;
    render();
    if (location.hash.startsWith('#modelo-')) { const alvo = document.getElementById(decodeURIComponent(location.hash.slice(1))); if (alvo) alvo.scrollIntoView({ block: 'center' }); }
  }

  filtros.addEventListener('click', (e) => { const b = e.target.closest('.mod-f'); if (!b) return; cat = b.dataset.cat; filtros.querySelectorAll('.mod-f').forEach((x) => x.classList.toggle('on', x === b)); render(); });
  busca.addEventListener('input', render);
  carregar();
})();
