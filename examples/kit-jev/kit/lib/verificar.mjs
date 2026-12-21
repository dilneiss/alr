// Checks the installation the way a person would use it: DNS, HTTPS, single login, each app opening behind the login,
// the model catalog, and one real Jev decision (and text-model decision) from inside the VPS.
import { lerEstado, gravarEstado, marcarPasso, saida, esperar, ErroKit } from './util.mjs';
import { apontaPara } from './dns.mjs';
import { ssh } from './ssh.mjs';
import { hostHub, hostApp, nomesDns } from './montagem.mjs';
import { porId } from './catalogo.mjs';
import { credenciaisLogin, DESTINO } from './publicar.mjs';

// Per-host cookies + redirects followed manually (to check the single login across subdomains)
class Navegador {
  constructor() { this.cookies = new Map(); }
  cabecalhoCookie(host) { const c = this.cookies.get(host); return c ? [...c.entries()].map(([k, v]) => `${k}=${v}`).join('; ') : ''; }
  guardar(host, setCookies) {
    for (const sc of setCookies) {
      const [par] = sc.split(';'); const i = par.indexOf('=');
      if (i < 1) continue;
      const k = par.slice(0, i).trim(), v = par.slice(i + 1).trim();
      if (!this.cookies.has(host)) this.cookies.set(host, new Map());
      if (!v || /max-age=0/i.test(sc)) this.cookies.get(host).delete(k); else this.cookies.get(host).set(k, v);
    }
  }
  async ir(url, { metodo = 'GET', corpo, seguir = true, html = true } = {}) {
    let atual = new URL(url), passos = 0, r;
    let m = metodo, b = corpo;
    for (;;) {
      const headers = { Accept: html ? 'text/html' : 'application/json', 'User-Agent': 'jev-kit-verify' };
      const ck = this.cabecalhoCookie(atual.host); if (ck) headers.Cookie = ck;
      if (b) headers['Content-Type'] = 'application/x-www-form-urlencoded';
      const ctrl = new AbortController(); const t = setTimeout(() => ctrl.abort(), 20_000);
      try { r = await fetch(atual, { method: m, headers, body: b, redirect: 'manual', signal: ctrl.signal }); }
      finally { clearTimeout(t); }
      this.guardar(atual.host, r.headers.getSetCookie ? r.headers.getSetCookie() : []);
      const loc = r.headers.get('location');
      if (!seguir || !loc || r.status < 300 || r.status >= 400 || ++passos > 10) break;
      atual = new URL(loc, atual); m = 'GET'; b = undefined;
    }
    const texto = await r.text().catch(() => '');
    return { status: r.status, url: atual.href, texto, location: r.headers.get('location') || '' };
  }
}

async function comPaciencia(fn, { tentativas = 12, espera = 10_000 } = {}) {
  let ultimo;
  for (let i = 0; i < tentativas; i++) {
    try { const r = await fn(); if (r.ok) return r; ultimo = r; } catch (e) { ultimo = { ok: false, error: e.cause?.code || e.message }; }
    await esperar(espera);
  }
  return ultimo;
}

export async function verificar({ quick = false } = {}) {
  const estado = lerEstado();
  const e = estado.choices;
  if (!estado.steps.publish) throw new ErroKit('not_published', 'Not published yet. Run "node kit/jev-kit.mjs publish" first.');
  const dominio = e.domain.name, ip = e.vps.ip, hub = hostHub(dominio);
  const obras = e.apps.filter((id) => porId(id)?.tipo === 'obra');
  const modelos = e.apps.filter((id) => porId(id)?.tipo === 'modelo');
  const publicos = new Set(e.public || []);
  const res = { ok: true, items: [] };
  const nota = (ok, name, detail) => { res.items.push({ ok, name, detail }); if (!ok) res.ok = false; (ok ? saida.ok : saida.falha).call(saida, `${name}${detail ? ` · ${detail}` : ''}`); };

  saida.titulo('DNS');
  for (const n of nomesDns(obras)) {
    const nome = `${n}.${dominio}`;
    const r = await comPaciencia(() => apontaPara(nome, ip), { tentativas: quick ? 1 : 6, espera: 10_000 });
    nota(!!r?.ok, nome, r?.ok ? `→ ${ip}` : `points to ${(r?.public || []).join(', ') || 'nothing'} (expected ${ip})`);
  }

  saida.titulo('HTTPS and single login');
  const nav = new Navegador();
  const h = await comPaciencia(async () => { const r = await nav.ir(`https://${hub}/healthz`, { html: false }); return { ok: r.status === 200, status: r.status }; },
    { tentativas: quick ? 2 : 18, espera: 10_000 });
  nota(!!h?.ok, `https://${hub}`, h?.ok ? 'valid certificate' : `no HTTPS yet (${h?.error || h?.status}); the certificate arrives within a few minutes`);
  if (!h?.ok) { gravarResultado(estado, res); return res; }

  const anon = await new Navegador().ir(`https://${hub}/`, { seguir: false });
  nota(anon.status === 302 && /\/login/.test(anon.location), 'hub without login', anon.status === 302 ? 'asks for login (correct)' : `answered ${anon.status} (should ask for login)`);
  const { user, password } = credenciaisLogin(estado);
  const form = new URLSearchParams({ email: user, password: password, next: `https://${hub}/` }).toString();
  const login = await nav.ir(`https://${hub}/login`, { metodo: 'POST', corpo: form });
  nota(login.status === 200 && !/\/login/.test(new URL(login.url).pathname), 'login', login.status === 200 ? 'signed in' : `failed (${login.status} at ${login.url})`);

  saida.titulo('Apps');
  for (const id of obras) {
    const url = `https://${hostApp(id, dominio)}/`;
    const r = await comPaciencia(async () => { const x = await nav.ir(url); return { ok: x.status === 200 && new URL(x.url).host === hostApp(id, dominio), x }; }, { tentativas: quick ? 1 : 6, espera: 10_000 });
    nota(!!r?.ok, `${porId(id).emoji} ${porId(id).titulo}`, r?.ok ? url : `${r?.x?.status || r?.error} at ${r?.x?.url || url}`);
    if (publicos.has(id)) {
      const a = await new Navegador().ir(url, { seguir: false });
      nota(a.status === 200, `   public: ${id}`, a.status === 200 ? 'opens without login' : `answered ${a.status}`);
    }
  }
  if (modelos.length) {
    const cat = await nav.ir(`https://${hub}/m/catalogo.json`, { html: false });
    let total = -1; try { total = JSON.parse(cat.texto).total; } catch { /* response is not JSON */ }
    nota(total === modelos.length, 'models', total === modelos.length ? `${total} in the hub catalog` : `catalog with ${total} (expected ${modelos.length})`);
    const amostra = quick ? modelos.slice(0, 3) : modelos;
    let falhas = 0;
    for (const id of amostra) {
      const r = await nav.ir(`https://${hub}/m/${id}/`);
      if (!(r.status === 200 && r.texto.includes('app.config.mjs'))) { falhas++; nota(false, `${porId(id).emoji} ${porId(id).titulo}`, `${r.status} at ${r.url}`); }
    }
    if (!falhas) nota(true, `${amostra.length} model pages`, 'open with login');
    for (const id of modelos.filter((x) => publicos.has(x))) {
      const a = await new Navegador().ir(`https://${hub}/m/${id}/`, { seguir: false });
      nota(a.status === 200, `   public: ${id}`, a.status === 200 ? 'opens without login' : `answered ${a.status}`);
    }
  }

  saida.titulo('Jev deciding (from inside the VPS)');
  const mensagem = 'Oi, quero comprar o plano anual, aceita pix?'; // i18n-exempt: Brazilian Portuguese customer-message fixture
  const script = `fetch('http://127.0.0.1:8787/v1/decide',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({app:'kit-verify',state:{message:${JSON.stringify(mensagem)}},questions:{purchase:{type:'noul',instructions:'Does the person want to buy?'}}})}).then(r=>r.json()).then(j=>console.log(JSON.stringify({ok:j.ok,buy:j.answers&&j.answers.purchase&&j.answers.purchase.noul,ms:j.latency_ms,error:j.error&&j.error.message})))`;
  const d = ssh(ip, `cd ${DESTINO}/deploy && docker compose exec -T gateway node -e "${script.replace(/"/g, '\\"')}"`, { timeout: 60_000 });
  let jev = {}; try { jev = JSON.parse(d.stdout.trim().split('\n').pop()); } catch { jev = { ok: false, error: d.stderr.trim().slice(-200) || d.stdout.trim().slice(-200) }; }
  nota(!!jev.ok && jev.buy > 0.5, 'Jev', jev.ok ? `answered in ${jev.ms} ms (wants to buy: ${Math.round(jev.buy * 100)}%)` : `failed: ${jev.error}`);
  if (e.llm !== 'off' && (e.apps.includes('estudio') || e.apps.includes('cluely'))) {
    const s2 = `fetch('http://127.0.0.1:8787/v1/llm/kit/chat/completions',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({messages:[{role:'user',content:'Say only: ok'}],max_tokens:5})}).then(r=>r.json()).then(j=>console.log(JSON.stringify({ok:!!(j.choices&&j.choices.length),error:j.error&&j.error.message})))`;
    const l = ssh(ip, `cd ${DESTINO}/deploy && docker compose exec -T gateway node -e "${s2.replace(/"/g, '\\"')}"`, { timeout: 60_000 });
    let x = {}; try { x = JSON.parse(l.stdout.trim().split('\n').pop()); } catch { x = { ok: false, error: l.stderr.trim().slice(-200) }; }
    nota(!!x.ok, 'text model (Studio and Mini Cluely)', x.ok ? 'answered' : `failed: ${x.error}`);
  }
  gravarResultado(estado, res);
  return res;
}

function gravarResultado(estado, res) {
  if (res.ok) marcarPasso(estado, 'verify', { items: res.items.length });
  else delete estado.steps.verify;
  estado.last_verify = { ok: res.ok, failures: res.items.filter((i) => !i.ok).map((i) => `${i.name}: ${i.detail}`) };
  gravarEstado(estado);
}
