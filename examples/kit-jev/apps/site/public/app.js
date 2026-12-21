// app.js — page entry point (Site That Reads Intentions). The content comes from dados/site.json.
// Modules: core (state/utilities) · pagina (doors and content) · sinais (tracker) · jev (decisions and adaptations) · sims.
import { $, html, ICON, iniciarSite, FORM } from './core.js';
import { montarPagina } from './pagina.js';
import './sinais.js';
import { montarJev } from './jev.js';
import { montarSims } from './sims.js';

async function boot() {
  const K = window.JevKit;
  const btSim = K.el('button', { class: 'jev-btn jev-btn--sm bt-simular', type: 'button', 'data-abrir-sims': '', title: 'A ghost cursor browses like a visitor and Jev builds the page for them' });
  btSim.innerHTML = String(html`${ICON('play')}<span class="jev-hide-mobile">Simulate visitor</span>`);
  K.mountTopbar({ title: 'Site That Reads Intent', tagline: 'Site That Reads Intent · the page builds itself for whoever opens it', actions: [btSim], footer: false });
  let dados, cfg;
  try {
    [dados, cfg] = await Promise.all([
      fetch('dados/site.json', { cache: 'no-cache' }).then((r) => { if (!r.ok) throw new Error('HTTP ' + r.status); return r.json(); }),
      K.api('/api/config', undefined, { silent: true }).catch(() => null),
    ]);
  } catch (e) {
    $('#pagina').innerHTML = '<p class="erro-carga">Could not load the page content. Reload in a moment.</p>';
    return;
  }
  iniciarSite(dados, cfg || { secoes: {}, perfis: {}, interesses: {}, objecoes: {}, acoes: {} });
  const marca = dados.marca.nome;
  const tit = document.querySelector('.jev-apptitle b');
  if (tit) tit.textContent = marca;
  document.title = `${marca} · Site That Reads Intent · Jev`;
  const cor = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
  if (cor) document.querySelector('meta[name="theme-color"]').setAttribute('content', cor);
  const fav = document.querySelector('link[rel="icon"]');
  if (fav) fav.href = `data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'><text y='.9em' font-size='90'>${dados.identidade.favicon}</text></svg>`)}`;
  $('#faixaDemo').innerHTML = String(html`<span class="faixa-selo">Jev demo</span><span>Demo page built from a business description. Almost everything starts closed: what you open teaches Jev to build the page for you. Only a summary of what you open leaves the browser, and the ${FORM()} is a demo.</span>`);
  montarPagina();
  montarJev();
  montarSims();
  document.body.classList.add('pronto');
}
boot();
